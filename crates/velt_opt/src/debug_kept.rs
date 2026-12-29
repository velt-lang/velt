//! What `velt dev` keeps of the debug pipeline's run over a program, to optimize only the
//! functions a later version changes to what the whole run would make of them.

use std::borrow::Cow;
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
    /// The functions the passes know by name.
    names: numrep::Names,
    /// The parameter facts the run used (`numrep::params::merge_rounded`).
    params: Arc<numrep::params::ParamFacts>,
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
    let names = numrep::Names::of(&program.funcs);
    let all: Vec<usize> = (0..program.funcs.len()).collect();
    debug_passes(program, (&names, &params), &all, t);
    // The allocator calls become std's hooks, as in the whole debug pipeline (`velt dev`'s
    // programs allocate through them).
    t.time("heap_calls", || heap_calls::run(program, false));
    let params = Arc::new(params);
    *running = crate::DevParams::used(params.clone());
    DebugKept {
        helpers,
        helper_bodies,
        names,
        params,
    }
}

/// The debug pipeline's per-function passes over the functions `which`, in order, with the
/// parameter facts `params` and the functions known by name.
fn debug_passes(
    program: &mut vir::Program,
    (names, params): (&numrep::Names, &numrep::params::ParamFacts),
    which: &[usize],
    t: &mut PassTimings,
) {
    let (names, params) = (Cow::Borrowed(names), Cow::Borrowed(params));
    let env = numrep::Env::with_params(&program.externs, names, &program.aggs, params);
    // Each function on its own, on every core: the passes read only `env` and the aggregates.
    // A pass's time is then the sum over the threads.
    let mut bodies: Vec<&mut vir::Function> = vec![];
    let (mut rest, mut at) = (&mut program.funcs[..], 0);
    for &i in which {
        let (f, after) = (rest.split_at_mut(i - at).1.split_first_mut()).expect("ICE: a function");
        (rest, at) = (after, i + 1);
        bodies.extend(f.has_body().then_some(f));
    }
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

/// The debug pipeline over the functions of `program` that `changes` names, whose other functions are
/// as the last run over it ([`optimize_debug_kept`]) left them. Refused, and the changed functions are
/// left half done, when that would change what the run makes of another function: a changed function
/// is (or was) a helper the others inline, or its calls pass a parameter what the callee's code
/// doesn't expect. Looks at what changed alone.
pub fn optimize_debug_delta(
    program: &mut vir::Program,
    kept: &mut DebugKept,
    changes: &vir::Changes,
    t: &mut PassTimings,
    running: &mut crate::DevParams,
) -> Result<(), String> {
    let changed = &changes.funcs[..];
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
    kept.helpers.resize(program.funcs.len(), false);
    let expects = |program: &vir::Program, id: u32| {
        let name = &program.funcs[id as usize].symbol;
        format!("the calls change what a parameter of `{name}` is known to hold")
    };
    for &i in changed {
        inline::run_helpers_into(program, i, &kept.helpers, &kept.helper_bodies);
        let calls = numrep::params::calls_of(&program.funcs[i]);
        numrep::params::hold(&kept.params, &program.funcs, &calls)
            .map_err(|id| expects(program, id))?;
        // What it takes itself was found of its callers, by the shape it had.
        let f = &program.funcs[i];
        let own = kept.params.get(&f.symbol);
        if own.is_some_and(|own| {
            own.len() != f.params.len() || !matches!(f.linkage, vir::Linkage::Internal)
        }) {
            return Err(expects(program, i as u32));
        }
    }
    // A table may be called through: any value.
    for i in changes.statics_now(program.statics.len()) {
        for (_, target) in &program.statics[i].relocs {
            if let vir::Const::Func(f) = target {
                let symbol = &program.funcs[f.0 as usize].symbol;
                if kept.params.contains_key(symbol) {
                    return Err(expects(program, f.0));
                }
            }
        }
    }
    kept.names.extend(&program.funcs);
    *running = crate::DevParams::used(kept.params.clone());
    debug_passes(program, (&kept.names, &kept.params), changed, t);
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
