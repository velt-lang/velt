//! The debug pipeline ([`crate::OptLevel::None`]).

use velt_vir::vir;

use crate::{dead_funcs, inline, numrep, numrep_cleanup, parallel, simplify_cfg, PassTimings};

/// Per function of `funcs`: is it one a debug build inlines into its callers ([`crate::OptLevel::None`]):
/// the compiler's small helpers and std's trivial functions, whose calls never reach the backend.
pub fn debug_inlined(funcs: &[vir::Function]) -> Vec<bool> {
    let mut helpers = numrep::int32_helpers(funcs);
    // The push at an array's length (`append_versions`): inline, as lowering once wrote it.
    for (h, f) in helpers.iter_mut().zip(funcs) {
        *h |= inline::is_append(f);
    }
    inline::std_forwarders(funcs, &mut helpers);
    helpers
}

/// The debug pipeline's per-function passes over the functions `which`.
///
/// What they make of a function comes from the function alone (and what it says of others: their
/// symbols and signatures), not from who calls it or what else the program has: its code is kept
/// for later builds, whose other functions may be others (`numrep::Env::alone`).
pub(crate) fn debug_passes(program: &mut vir::Program, which: Vec<usize>, t: &mut PassTimings) {
    let env = numrep::Env::alone(&program.externs, &program.funcs, &program.aggs);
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

/// The debug pipeline ([`crate::OptLevel::None`]) over `program`, and which functions it inlined into
/// which, by symbol: (caller, the functions inlined into it). A caller's code then depends on what
/// theirs does. One can come twice.
pub fn optimize_debug_noting(
    program: &mut vir::Program,
    t: &mut PassTimings,
) -> Vec<(String, Vec<String>)> {
    let mut inlined = optimize_debug(program, t);
    let mut names = inlined.named(&program.funcs);
    inlined = crate::finish(program, false, t);
    names.extend(inlined.named(&program.funcs));
    // The functions are renumbered here.
    t.time("dead_funcs", || dead_funcs::run(program));
    names
}

/// The debug pipeline up to the steps every pipeline ends with ([`finish`]).
pub(crate) fn optimize_debug(program: &mut vir::Program, t: &mut PassTimings) -> inline::Inlined {
    let helpers = debug_inlined(&program.funcs);
    let mut inlined = inline::Inlined::default();
    if helpers.contains(&true) {
        inlined = t.time("inline", || inline::run_helpers(program, &helpers));
    }
    debug_passes(program, (0..program.funcs.len()).collect(), t);
    inlined
}
