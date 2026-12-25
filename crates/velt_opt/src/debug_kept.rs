//! What `velt dev` keeps of the debug pipeline's run over a program, to optimize only the
//! functions a later version changes to what the whole run would make of them.

use velt_vir::vir;

use crate::PassTimings;
use crate::{debug_inlined, heap_calls, inline, numrep, numrep_cleanup, parallel, simplify_cfg};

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
    params: numrep::params::ParamFacts,
}

/// The debug pipeline ([`OptLevel::None`]) over `program`, keeping what
/// [`optimize_debug_delta`] needs. What it knows of the parameters from the calls is rounded, so
/// that few edits change it (`numrep::params::merge_rounded`).
pub fn optimize_debug_kept(program: &mut vir::Program, t: &mut PassTimings) -> DebugKept {
    let helpers = debug_inlined(&program.funcs);
    let helper_bodies = (helpers.iter().enumerate())
        .filter(|(_, h)| **h)
        .map(|(i, _)| (i, program.funcs[i].clone()))
        .collect();
    if helpers.contains(&true) {
        t.time("inline", || inline::run_helpers(program, &helpers));
    }
    let calls: Vec<_> = program.funcs.iter().map(numrep::params::calls_of).collect();
    let params = numrep::params::merge_rounded(&program.funcs, &program.statics, &calls);
    debug_passes(
        program,
        params.clone(),
        (0..program.funcs.len()).collect(),
        t,
    );
    // The allocator calls become std's hooks, as in the whole debug pipeline (`velt dev`'s
    // programs allocate through them).
    t.time("heap_calls", || heap_calls::run(program, false));
    DebugKept {
        helpers,
        helper_bodies,
        calls,
        params,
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
        .filter(|(i, f)| wanted[*i] && !f.blocks.is_empty())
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
        velt_common::ice::noting(func, narrow, |f| velt_vir::working_on("optimizing", f));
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
) -> Result<(), String> {
    let n = program.funcs.len();
    // The helpers of the changed functions, as the whole run would find them.
    let now = debug_inlined_at(&program.funcs, &kept.helpers, changed);
    for &i in changed {
        let was = kept.helpers.get(i).copied().unwrap_or(false);
        if was || now.contains(&i) {
            return Err(format!(
                "`{}` is inlined into its callers",
                program.funcs[i].symbol
            ));
        }
    }
    kept.helpers.resize(n, false);
    let mut calls = kept.calls.clone();
    calls.resize(n, Default::default());
    let mut inlined: Vec<(usize, vir::Function)> = vec![];
    for &i in changed {
        let before = program.funcs[i].clone();
        inline::run_helpers_into(program, i, &kept.helpers, &kept.helper_bodies);
        calls[i] = numrep::params::calls_of(&program.funcs[i]);
        inlined.push((i, before));
    }
    let params = numrep::params::merge_rounded(&program.funcs, &program.statics, &calls);
    if params != kept.params {
        for (i, before) in inlined {
            program.funcs[i] = before;
        }
        return Err("the calls change what a parameter is known to hold".into());
    }
    kept.calls = calls;
    debug_passes(program, params, changed.to_vec(), t);
    Ok(())
}

/// The debug pipeline's last step over a program [`optimize_debug_delta`] changed: its allocator
/// calls become std's hooks (`heap_calls`), once the driver marked what the start-up check
/// reaches, as the whole pipeline's last step does after that marking. Only the changed functions
/// still call an allocator extern.
pub fn debug_delta_heap_calls(program: &mut vir::Program) {
    heap_calls::run(program, false);
}

/// Which of the functions `changed` [`debug_inlined`] would make helpers, the others' as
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
