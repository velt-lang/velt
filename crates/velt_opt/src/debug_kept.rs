//! What `velt dev` keeps of the debug pipeline's run over a program, to optimize only the
//! functions a later version changes to what the whole run would make of them.

use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use velt_vir::vir;

use crate::PassTimings;
use crate::{heap_calls, inline, numrep, numrep_cleanup, parallel, simplify_cfg};

/// What `velt dev` keeps of the debug pipeline's run over a program ([`optimize_debug_kept`]),
/// to optimize only the functions a later version changes ([`optimize_debug_delta`]) to what
/// the whole run would make of them.
pub struct DebugKept {
    /// The helpers inlined into their callers ([`debug_inlined`]).
    helpers: Vec<bool>,
    /// Their bodies as lowered, which the inliner copies.
    helper_bodies: rustc_hash::FxHashMap<usize, vir::Function>,
    /// Each function's part of the parameter facts, after inlining (`numrep::params`).
    calls: Vec<numrep::params::Calls>,
    /// The parameter facts the run used (`numrep::params::merge_rounded`).
    params: Arc<numrep::params::ParamFacts>,
    /// What else those are made of.
    rest: FactsRest,
}

impl DebugKept {
    /// Puts away the bodies of `program`, which this is of ([`vir::Function::pack`]), but for those a
    /// later version's functions take in: the helpers', the ones always inlined (into std's heap
    /// hooks), and the start-up check's, whose calls are followed at every version. Stops, some
    /// done, once `waiting` is set.
    pub fn pack(&self, program: &mut vir::Program, waiting: &AtomicBool) {
        let helper = |i: usize| self.helpers.get(i).copied().unwrap_or(false);
        let mut funcs: Vec<&mut vir::Function> = (program.funcs.iter_mut().enumerate())
            .filter(|(i, f)| !f.blocks.is_empty() && !helper(*i))
            .filter(|(_, f)| f.inline != vir::Inline::Always && !f.baseline)
            .map(|(_, f)| f)
            .collect();
        parallel::for_each(
            &mut funcs,
            || (),
            |(), f| {
                if !waiting.load(Ordering::Relaxed) {
                    f.pack();
                }
            },
        );
    }
}

/// What the parameter facts are made of besides the calls (`numrep::params::merge`).
#[derive(PartialEq)]
struct FactsRest {
    /// Of each function: a hash of its symbol, linkage and parameters.
    heads: Vec<u64>,
    /// Of each function: do the statics hold its address?
    held: Vec<bool>,
}

impl FactsRest {
    /// Of `program`, where the functions `changed` alone are others than `was` has.
    fn of(program: &vir::Program, was: Option<(&FactsRest, &[usize])>) -> FactsRest {
        let head = |f: &vir::Function| {
            let mut h = rustc_hash::FxHasher::default();
            (&f.symbol, &f.params).hash(&mut h);
            matches!(f.linkage, vir::Linkage::Internal).hash(&mut h);
            h.finish()
        };
        let heads = match was {
            None => program.funcs.iter().map(head).collect(),
            Some((was, changed)) => {
                let mut heads = was.heads.clone();
                heads.extend(program.funcs.iter().skip(heads.len()).map(head));
                (changed.iter()).for_each(|&i| heads[i] = head(&program.funcs[i]));
                heads
            }
        };
        let mut held = vec![false; program.funcs.len()];
        for (_, c) in program.statics.iter().flat_map(|s| &s.relocs) {
            if let vir::Const::Func(f) = c {
                held.get_mut(f.0 as usize)
                    .into_iter()
                    .for_each(|h| *h = true);
            }
        }
        FactsRest { heads, held }
    }
}

/// The debug pipeline ([`OptLevel::None`]) over `program`, keeping what
/// [`optimize_debug_delta`] needs. What it knows of the parameters from the calls is rounded, so
/// that few edits change it (`numrep::params::merge_rounded`).
pub fn optimize_debug_kept(
    program: &mut vir::Program,
    t: &mut PassTimings,
    running: &mut crate::DevParams,
) -> DebugKept {
    let inline::Helped {
        helpers,
        bodies: helper_bodies,
        calls,
    } = t.time("inline", || inline::help(program));
    let params = running.include_running(numrep::params::merge_rounded(
        &program.funcs,
        &program.statics,
        &calls,
    ));
    debug_passes(
        program,
        params.clone(),
        (0..program.funcs.len()).collect(),
        t,
    );
    // The allocator calls become std's hooks, as in the whole debug pipeline (`velt dev`'s
    // programs allocate through them).
    t.time("heap_calls", || heap_calls::run(program, false));
    let rest = FactsRest::of(program, None);
    let params = Arc::new(params);
    *running = crate::DevParams::used(params.clone());
    DebugKept {
        helpers,
        helper_bodies,
        calls,
        params,
        rest,
    }
}

/// The debug pipeline's per-function passes over the functions `which`, with the parameter
/// facts `params`.
fn debug_passes(
    program: &mut vir::Program,
    params: numrep::params::ParamFacts,
    which: Vec<usize>,
    t: &mut PassTimings,
) {
    let env = numrep::Env::with_params(&program.externs, &program.funcs, &program.aggs, params);
    let mut wanted = vec![false; program.funcs.len()];
    which.iter().for_each(|&i| wanted[i] = true);
    // Each function on its own, on every core: the passes read only `env` and the aggregates.
    // A pass's time is then the sum over the threads.
    let mut bodies: Vec<&mut vir::Function> = (program.funcs.iter_mut().enumerate())
        .filter(|(i, f)| wanted[*i] && f.has_body())
        .map(|(_, f)| f)
        .collect();
    let aggs = &program.aggs;
    let per_thread = parallel::for_each(&mut bodies, PassTimings::new, |t, func| {
        let narrow = |func: &mut &mut vir::Function| {
            t.time("simplify_cfg", || simplify_cfg::run(func));
            if t.time("numrep", || numrep::run(&env, func)) {
                numrep_cleanup(aggs, func, t);
            }
        };
        func.with_body(|mut func| {
            velt_common::ice::noting(&mut func, narrow, |f| velt_vir::working_on("optimizing", f));
        });
    });
    per_thread.iter().for_each(|thread| t.add(thread));
}

/// The debug pipeline over the functions `changed` of `program`, whose other functions are as
/// the last run over it ([`optimize_debug_kept`]) left them. Refused, and nothing is changed,
/// when that would change what the run makes of another function: a changed function is (or
/// was) a helper the others inline, or the calls change a parameter fact.
pub fn optimize_debug_delta(
    program: &mut vir::Program,
    kept: &mut DebugKept,
    changed: &[usize],
    t: &mut PassTimings,
    running: &mut crate::DevParams,
) -> Result<(), String> {
    let n = program.funcs.len();
    for &i in changed {
        let was = kept.helpers.get(i).copied().unwrap_or(false);
        if was || is_inlined(&program.funcs, &kept.helpers, i) {
            return Err(format!(
                "`{}` is inlined into its callers",
                program.funcs[i].symbol
            ));
        }
    }
    debug_assert!(
        debug_inlined_at(&program.funcs, &kept.helpers, changed).is_empty(),
        "ICE: a changed function is a helper after all"
    );
    kept.helpers.resize(n, false);
    let mut others = kept.calls.len() != n;
    kept.calls.resize(n, Default::default());
    // What is put back when the edit is refused.
    let mut before: Vec<(usize, vir::Function, numrep::params::Calls)> = vec![];
    for &i in changed {
        let function = program.funcs[i].clone();
        inline::run_helpers_into(program, i, &kept.helpers, &kept.helper_bodies);
        let calls = numrep::params::calls_of(&program.funcs[i]);
        others |= calls != kept.calls[i];
        let calls = std::mem::replace(&mut kept.calls[i], calls);
        before.push((i, function, calls));
    }
    // The facts are of every call of the program: the same calls, the same facts.
    let rest = FactsRest::of(program, Some((&kept.rest, changed)));
    let whole = |program: &vir::Program, kept: &DebugKept| {
        running.include_running(numrep::params::merge_rounded(
            &program.funcs,
            &program.statics,
            &kept.calls,
        ))
    };
    if others || rest != kept.rest {
        if whole(program, kept) != *kept.params {
            for (i, function, calls) in before {
                program.funcs[i] = function;
                kept.calls[i] = calls;
            }
            return Err("the calls change what a parameter is known to hold".into());
        }
    } else {
        debug_assert!(
            whole(program, kept) == *kept.params,
            "ICE: the same calls give other facts"
        );
    }
    kept.rest = rest;
    *running = crate::DevParams::used(kept.params.clone());
    debug_passes(program, (*kept.params).clone(), changed.to_vec(), t);
    Ok(())
}

/// Would [`debug_inlined`] make function `i` a helper, where the others are ones as `helpers` says?
fn is_inlined(funcs: &[vir::Function], helpers: &[bool], i: usize) -> bool {
    let named = |i: usize| {
        inline::is_append(&funcs[i]) || numrep::int32_helpers(std::slice::from_ref(&funcs[i]))[0]
    };
    let helper =
        |c: usize| helpers.get(c).copied().unwrap_or(false) || (c < funcs.len() && named(c));
    named(i) || inline::helpers::is_std_forwarder(funcs, i, helper)
}

/// The debug pipeline's last step over a program [`optimize_debug_delta`] changed: its allocator
/// calls become std's hooks (`heap_calls`), once the driver marked what the start-up check
/// reaches, as the whole pipeline's last step does after that marking. Only the functions `changed`
/// still call an allocator extern.
pub fn debug_delta_heap_calls(program: &mut vir::Program, changed: &[usize]) {
    let of: Vec<_> = changed.iter().map(|&i| vir::FuncId(i as u32)).collect();
    heap_calls::run_in(program, false, &of);
    debug_assert!(
        !heap_calls::run(program, false),
        "ICE: a kept function calls the allocator"
    );
}

/// [`is_inlined`] as the whole run answers it: which of the functions `changed` [`debug_inlined`] would make helpers, the others' as
/// `helpers` says.
fn debug_inlined_at(funcs: &[vir::Function], helpers: &[bool], changed: &[usize]) -> Vec<usize> {
    let int32 = numrep::int32_helpers(funcs);
    let mut mask: Vec<bool> = (0..funcs.len())
        .map(|i| helpers.get(i).copied().unwrap_or(false) || int32[i])
        .collect();
    for &i in changed {
        mask[i] = int32[i] || inline::is_append(&funcs[i]);
    }
    let before = mask.clone();
    inline::std_forwarders(funcs, &mut mask);
    (changed.iter().copied())
        .filter(|&i| (mask[i] && !before[i]) || int32[i] || inline::is_append(&funcs[i]))
        .collect()
}
