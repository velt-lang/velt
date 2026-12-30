//! What `velt dev` keeps of the debug pipeline's run over a program, to optimize only the
//! functions a later version changes to what the whole run would make of them.

use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use velt_vir::{vir, Changed};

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
    /// The parameter facts the run used (`numrep::params::merge_rounded`), in what the passes read.
    env: numrep::Env<'static>,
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
struct FactsRest {
    /// Of each function: a hash of its symbol, linkage and parameters.
    heads: Vec<u64>,
    /// Of each function: do the statics hold its address?
    held: Vec<bool>,
    /// How many statics there were.
    statics: usize,
}

impl FactsRest {
    fn of(program: &vir::Program) -> FactsRest {
        let heads = program.funcs.iter().map(head).collect();
        let mut held = vec![false; program.funcs.len()];
        for (_, c) in program.statics.iter().flat_map(|s| &s.relocs) {
            if let vir::Const::Func(f) = c {
                held.get_mut(f.0 as usize)
                    .into_iter()
                    .for_each(|h| *h = true);
            }
        }
        let statics = program.statics.len();
        FactsRest {
            heads,
            held,
            statics,
        }
    }

    fn is(&self, other: &FactsRest) -> bool {
        self.heads == other.heads && self.held == other.held
    }

    /// Is it the same for `program`, where only what is `changed` is new since? `false` where that isn't known.
    fn stays(&self, program: &vir::Program, changed: &Changed) -> bool {
        let heads = |&i: &usize| self.heads.get(i) == Some(&head(&program.funcs[i]));
        // (Another table where one was: it may hold an address no more.)
        let held = |&i: &usize| {
            i >= self.statics
                && (program.statics[i].relocs.iter()).all(|(_, c)| match c {
                    vir::Const::Func(f) => self.held.get(f.0 as usize) == Some(&true),
                    _ => true,
                })
        };
        // (With other symbols a function that isn't `changed` may have another, `$dup2` say.)
        !changed.symbols
            && self.heads.len() == program.funcs.len()
            && changed.functions.iter().all(heads)
            && changed.statics.iter().all(held)
    }
}

/// Of a function what the parameter facts are made of.
fn head(f: &vir::Function) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    (&f.symbol, &f.params).hash(&mut h);
    matches!(f.linkage, vir::Linkage::Internal).hash(&mut h);
    h.finish()
}

/// The debug pipeline ([`OptLevel::None`]) over `program`, keeping what
/// [`optimize_debug_delta`] needs. What it knows of the parameters from the calls is rounded, so
/// that few edits change it (`numrep::params::merge_rounded`). The functions are verified as they
/// were lowered while their bodies are out for the first step: what is wrong with one is the error.
///
/// `reader` is given the program and reads each function that is put away once it is as it stays,
/// before it is put away again: a caller that is to read them all has no body taken out for it. What
/// it says, by function; `None` of one it didn't get.
pub fn optimize_debug_kept<R: Send>(
    program: &mut vir::Program,
    t: &mut PassTimings,
    running: &mut crate::DevParams,
    reader: impl for<'p> Fn(&'p vir::Program) -> Reader<'p, R>,
) -> Result<(DebugKept, Vec<Option<R>>), Vec<String>> {
    let inline::Helped {
        helpers,
        bodies: helper_bodies,
        calls,
        left,
    } = t.time("inline", || inline::help(program, true))?;
    let params = running.include_running(numrep::params::merge_rounded(
        &program.funcs,
        &program.statics,
        &calls,
    ));
    let params = Arc::new(params);
    let env = numrep::Env::with_params(
        &program.externs,
        &program.funcs,
        &program.aggs,
        params.clone(),
    );
    let env = env.owned();
    // The allocator calls become std's hooks, as in the whole debug pipeline (`velt dev`'s
    // programs allocate through them): while each function's body is out for its passes.
    let turn = heap_calls::Turn::of(program);
    let Away {
        t: passes,
        mut taken,
        read,
        funcs,
        ..
    } = {
        let read = reader(program);
        passes_put_away(program, &env, &turn, (&left, &calls), &*read)?
    };
    t.add(&passes);
    let mut out = vec![];
    out.resize_with(program.funcs.len(), || None);
    let mut others = vec![true; program.funcs.len()];
    for (i, f) in funcs {
        (program.funcs[i], others[i]) = (f, false);
    }
    read.into_iter().for_each(|(i, r)| out[i] = Some(r));
    let others: Vec<usize> = (0..others.len()).filter(|&i| others[i]).collect();
    taken.extend(debug_passes(program, &env, &others, t, |i, f, externs| {
        turn.take(vir::FuncId(i as u32), f, externs)
    }));
    let all: Vec<_> = (0..program.funcs.len() as u32).map(vir::FuncId).collect();
    t.time("heap_calls", || {
        heap_calls::finish(program, false, &all, turn, taken)
    });
    let rest = FactsRest::of(program);
    *running = crate::DevParams::used(params.clone());
    let kept = DebugKept {
        helpers,
        helper_bodies,
        calls,
        env,
        rest,
    };
    Ok((kept, out))
}

/// What reads a program's functions, by index ([`optimize_debug_kept`]).
pub type Reader<'p, R> = Box<dyn Fn(usize, &vir::Function) -> R + Sync + 'p>;

/// The passes over one function, whose time `t` gets.
fn passes_over(
    env: &numrep::Env,
    aggs: &[vir::AggLayout],
    mut func: &mut vir::Function,
    t: &mut PassTimings,
) {
    let narrow = |func: &mut &mut vir::Function| {
        t.time("simplify_cfg", || simplify_cfg::run(func));
        if t.time("numrep", || numrep::run(env, func)) {
            numrep_cleanup(aggs, func, t);
        }
    };
    velt_common::ice::noting(&mut func, narrow, |f| velt_vir::working_on("optimizing", f));
}

/// What [`passes_put_away`] did, in no order.
struct Away<R> {
    t: PassTimings,
    taken: Vec<heap_calls::Taken>,
    read: Vec<(usize, R)>,
    funcs: Vec<(usize, vir::Function)>,
    wrong: Vec<(usize, Vec<String>)>,
}

/// [`debug_passes`] and the allocator's calls over the functions of `program` whose bodies are put
/// away, each read by `read` where nothing more changes it: a body is taken out once for all three.
/// What becomes of them stands beside the program, whose declarations `read` goes by. Those `left` as
/// they were lowered ([`inline::Helped`]) are verified first: what is wrong with any is the error, in
/// the functions' order. `calls`: what was noted of each.
fn passes_put_away<R: Send>(
    program: &vir::Program,
    env: &numrep::Env<'_>,
    turn: &heap_calls::Turn,
    (left, calls): (&[bool], &[numrep::params::Calls]),
    read: &(dyn Fn(usize, &vir::Function) -> R + Sync),
) -> Result<Away<R>, Vec<String>> {
    let mut which: Vec<usize> = (0..program.funcs.len())
        .filter(|&i| program.funcs[i].is_packed())
        .collect();
    let new = || Away {
        t: PassTimings::new(),
        taken: vec![],
        read: vec![],
        funcs: vec![],
        wrong: vec![],
    };
    let per_thread = parallel::for_each(&mut which, new, |away, &mut i| {
        let mut func = program.funcs[i].whole().into_owned();
        let at = vir::FuncId(i as u32);
        if left[i] {
            let verified = || velt_vir::verify_function(program, at, &func);
            if let Err(errs) = away.t.time("verify", verified) {
                return away.wrong.push((i, errs));
            }
            debug_assert_eq!(numrep::params::calls_of(&func), calls[i], "{}", func.symbol);
        }
        passes_over(env, &program.aggs, &mut func, &mut away.t);
        let taken = (away.t).time("heap_calls", || turn.take(at, &mut func, &program.externs));
        if taken.is_done() && !turn.is_hook(at) {
            away.read.push((i, away.t.time("read", || read(i, &func))));
        }
        away.taken.push(taken);
        func.pack();
        away.funcs.push((i, func));
    });
    let mut all = new();
    for away in per_thread {
        all.t.add(&away.t);
        all.taken.extend(away.taken);
        all.read.extend(away.read);
        all.funcs.extend(away.funcs);
        all.wrong.extend(away.wrong);
    }
    if !all.wrong.is_empty() {
        all.wrong.sort_by_key(|(i, _)| *i);
        return Err(all.wrong.into_iter().flat_map(|(_, e)| e).collect());
    }
    Ok(all)
}

/// The debug pipeline's per-function passes over the functions `which`, and `then` over each before its body is put away again: what that says, in no
/// order.
fn debug_passes<R: Send>(
    program: &mut vir::Program,
    env: &numrep::Env<'_>,
    which: &[usize],
    t: &mut PassTimings,
    then: impl Fn(usize, &mut vir::Function, &[vir::ExternFn]) -> R + Sync,
) -> Vec<R> {
    let mut wanted = vec![false; program.funcs.len()];
    which.iter().for_each(|&i| wanted[i] = true);
    // Each function on its own, on every core: the passes read only `env` and the aggregates.
    // A pass's time is then the sum over the threads.
    let mut bodies: Vec<(usize, &mut vir::Function)> = (program.funcs.iter_mut().enumerate())
        .filter(|(i, f)| wanted[*i] && f.has_body())
        .collect();
    let (aggs, externs) = (&program.aggs, &program.externs);
    let new = || (PassTimings::new(), vec![]);
    let per_thread = parallel::for_each(&mut bodies, new, |(t, said), (i, func)| {
        func.with_body(|func| {
            passes_over(env, aggs, func, t);
            said.push(t.time("heap_calls", || then(*i, func, externs)));
        });
    });
    let mut out = vec![];
    for (thread, said) in per_thread {
        t.add(&thread);
        out.extend(said);
    }
    out
}

/// The debug pipeline over the functions `changed` of `program`, whose other functions are as
/// the last run over it ([`optimize_debug_kept`]) left them. Refused, and nothing is changed,
/// when that would change what the run makes of another function: a changed function is (or
/// was) a helper the others inline, or the calls change a parameter fact.
pub fn optimize_debug_delta(
    program: &mut vir::Program,
    kept: &mut DebugKept,
    new: &Changed,
    t: &mut PassTimings,
    running: &mut crate::DevParams,
) -> Result<(), String> {
    let n = program.funcs.len();
    let changed = &new.functions[..];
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
    let rest = (!kept.rest.stays(program, new)).then(|| FactsRest::of(program));
    debug_assert!(
        rest.is_some() || FactsRest::of(program).is(&kept.rest),
        "ICE: another function or table nobody told"
    );
    let whole = |program: &vir::Program, kept: &DebugKept| {
        running.include_running(numrep::params::merge_rounded(
            &program.funcs,
            &program.statics,
            &kept.calls,
        ))
    };
    if others || rest.as_ref().is_some_and(|rest| !rest.is(&kept.rest)) {
        if whole(program, kept) != *kept.env.params {
            for (i, function, calls) in before {
                program.funcs[i] = function;
                kept.calls[i] = calls;
            }
            return Err("the calls change what a parameter is known to hold".into());
        }
    } else {
        debug_assert!(
            whole(program, kept) == *kept.env.params,
            "ICE: the same calls give other facts"
        );
    }
    if let Some(rest) = rest {
        kept.rest = rest;
    }
    kept.rest.statics = program.statics.len();
    *running = crate::DevParams::used(kept.env.params.clone());
    (kept.env).again(&program.externs, &program.funcs, &program.aggs, new);
    debug_passes(program, &kept.env, changed, t, |_, _, _| ());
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

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{AggLayout, Function, Linkage, Program, Ty};

    fn program(symbols: &[&str], aggs: &[&str]) -> Program {
        let function = |s: &&str| Function::new(s.to_string(), vec![], Ty::Unit, Linkage::Internal);
        let agg = |name: &&str| AggLayout {
            name: name.to_string(),
            size: 24,
            align: 8,
            fields: vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
        };
        Program {
            aggs: aggs.iter().map(agg).collect(),
            funcs: symbols.iter().map(function).collect(),
            externs: vec![],
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        }
    }

    /// A function that takes another's symbol makes that one's another, which nobody lowered again.
    #[test]
    fn another_symbol_may_be_that_of_a_function_that_was_not_changed() {
        let rest = FactsRest::of(&program(&["a", "b"], &[]));
        let next = program(&["b", "b$dup2"], &[]);
        let mut changed = Changed {
            functions: vec![0],
            ..Changed::default()
        };
        assert!(rest.stays(&program(&["a", "b"], &[]), &changed));
        changed.symbols = true;
        assert!(!rest.stays(&next, &changed));
        assert!(!FactsRest::of(&next).is(&rest));
    }

    /// The pipeline adds functions after its passes (the allocator's wrappers), which the next save finds.
    #[test]
    fn functions_added_after_the_passes_are_known_at_the_next_save() {
        let first = program(&["a"], &["string"]);
        let params = Arc::new(numrep::params::ParamFacts::default());
        let env = numrep::Env::with_params(&first.externs, &first.funcs, &first.aggs, params);
        let mut env = env.owned();
        let next = program(&["a", "added"], &["string"]);
        env.again(&next.externs, &next.funcs, &next.aggs, &Changed::default());
        assert_eq!(env.functions(), 2);
    }

    /// The layout of arrays is made where a program has its first one.
    #[test]
    fn the_first_array_of_a_program_is_known_from_the_save_that_brings_it() {
        let of = |p: &Program| {
            let params = Arc::new(numrep::params::ParamFacts::default());
            numrep::Env::with_params(&p.externs, &p.funcs, &p.aggs, params).owned()
        };
        let mut env = of(&program(&["a"], &["string"]));
        let next = program(&["a"], &["string", velt_vir::ARRAY_AGG_NAME]);
        let changed = Changed {
            aggs: vec![1],
            ..Changed::default()
        };
        env.again(&next.externs, &next.funcs, &next.aggs, &changed);
        assert!(env.array.is_some() && env.array == of(&next).array);
    }
}
