//! The debug pipeline ([`crate::OptLevel::None`]).
//!
//! What it makes of a function is kept for later builds (#5249), so it may depend only on the
//! function, on what lowering answered about it, on the constants its callers pass it
//! ([`crate::Passed`]), which are asked for again, and on the functions inlined into it, which it
//! names ([`optimize_debug_noting`]). One thing it doesn't name: that a callee was *not* inlined,
//! as it was too large. In a program where that callee is small, the kept caller calls it all the
//! same: right, but not what building the caller anew would give.

use rustc_hash::FxHashMap;
use velt_vir::vir;

use crate::numrep::params::ParamFacts;
use crate::{inline, numrep, numrep_cleanup, parallel, simplify_cfg, PassTimings, Passed};

/// Per function of `funcs`: is it one a debug build inlines into its callers ([`crate::OptLevel::None`]):
/// the compiler's small helpers and std's trivial functions, whose calls never reach the backend.
pub fn debug_inlined(funcs: &[vir::Function], kept: &KeptCalls) -> Vec<bool> {
    let mut helpers = numrep::int32_helpers(funcs);
    // The push at an array's length (`append_versions`): inline, as lowering once wrote it.
    for (h, f) in helpers.iter_mut().zip(funcs) {
        *h |= inline::is_append(f);
    }
    inline::std_forwarders(funcs, kept, &mut helpers);
    helpers
}

/// The debug pipeline's per-function passes over the functions `which`.
///
/// What they make of a function comes from the function (and what it says of others: their
/// symbols and signatures) and from `params`, what its callers pass it, not from what else the
/// program has: its code is kept for later builds, whose other functions may be others
/// (`numrep::Env::debug`).
pub(crate) fn debug_passes(
    program: &mut vir::Program,
    kept: &KeptCalls,
    params: ParamFacts,
    which: Vec<usize>,
    t: &mut PassTimings,
) {
    let env = numrep::Env::debug(
        &program.externs,
        &program.funcs,
        &program.aggs,
        params,
        kept,
    );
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

/// What functions without a body here call or take the address of: functions kept from an earlier
/// build, whose code is there already. By symbol, as functions are renumbered.
#[derive(Clone, Debug, Default)]
pub struct KeptCalls {
    pub calls: FxHashMap<String, Vec<String>>,
    /// Those that [`trivial_std`](crate::trivial_std) was true of.
    pub trivial: rustc_hash::FxHashSet<String>,
    /// What they pass the functions they call ([`crate::passes`]).
    pub passes: FxHashMap<String, Vec<u8>>,
}

impl KeptCalls {
    /// The callees of each function of `program`, by index; empty for one that isn't kept.
    pub(crate) fn by_index(&self, program: &vir::Program) -> Vec<Vec<usize>> {
        if self.calls.is_empty() {
            return vec![];
        }
        let at: FxHashMap<&str, usize> = (program.funcs.iter().enumerate())
            .map(|(i, f)| (f.symbol.as_str(), i))
            .collect();
        (program.funcs.iter())
            .map(|f| {
                let calls = self.calls.get(&f.symbol).into_iter().flatten();
                calls.filter_map(|c| at.get(c.as_str()).copied()).collect()
            })
            .collect()
    }

    /// Does a kept function that `program` has call `symbol`?
    pub(crate) fn call(&self, program: &vir::Program, symbol: &str) -> bool {
        !self.calls.is_empty()
            && (program.funcs.iter())
                .filter_map(|f| self.calls.get(&f.symbol))
                .any(|calls| calls.iter().any(|c| c == symbol))
    }
}

/// The debug pipeline ([`crate::OptLevel::None`]) over `program`, and which functions it inlined into
/// which, by symbol: (caller, the functions inlined into it). A caller's code then depends on what
/// theirs does. One can come twice. What the functions of `kept` call stays in the program, and the
/// allocator's wrappers are made where they call them (`heap_calls`).
pub fn optimize_debug_noting(
    program: &mut vir::Program,
    kept: &KeptCalls,
    t: &mut PassTimings,
) -> Vec<(String, Vec<String>)> {
    let mut inlined = optimize_debug(program, kept, t);
    let mut names = inlined.named(&program.funcs);
    inlined = crate::finish(program, false, kept, t);
    names.extend(inlined.named(&program.funcs));
    // The functions are renumbered here.
    crate::remove_unused(program, kept, t);
    names
}

/// The debug pipeline up to the steps every pipeline ends with ([`finish`]).
pub(crate) fn optimize_debug(
    program: &mut vir::Program,
    kept: &KeptCalls,
    t: &mut PassTimings,
) -> inline::Inlined {
    // Before inlining, which leaves a caller's constants as they are: known then of the functions
    // of a build that takes some and must know which it can (`Passed`).
    let funcs: Vec<&vir::Function> = program.funcs.iter().collect();
    let passed = t.time("numrep", || {
        Passed::of(&funcs, &program.statics, &kept.passes)
    });
    let helpers = debug_inlined(&program.funcs, kept);
    let mut inlined = inline::Inlined::default();
    if helpers.contains(&true) {
        inlined = t.time("inline", || inline::run_helpers(program, &helpers));
    }
    let all = (0..program.funcs.len()).collect();
    debug_passes(program, kept, passed.facts, all, t);
    inlined
}
