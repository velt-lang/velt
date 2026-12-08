//! The inliner's entry for a driver that optimizes the program a group of the call graph at a
//! time ([`run_group`]), and the call graph's facts it reads ([`CallCounts`]).

use rustc_hash::FxHashMap;
use velt_vir::vir::{FuncId, Program};

use super::{visit, Budget, State};
use crate::callgraph::CallGraph;

/// Inline into the members of one group of the call graph, `members`, in that order, from their
/// callees as they are now: one round, for a driver that optimizes the program a group at a time,
/// callees' groups first, each to completion (so a callee outside the group is final). Returns
/// whether anything was inlined; the driver repeats it, with the round's other passes, until
/// nothing is. What a member inlines depends on it, its callees and `counts` only, never on the
/// order of the other groups: a library member spends its own allowance ([`local`](super::budget::local)), and
/// the called-once rule reads `counts`, taken once before the groups. The root module's members
/// share the program's budget, first come, first served (nothing is set aside for them).
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "for the group-at-a-time driver (`VELT_OPT_BOTTOM_UP`), next"
    )
)]
pub(crate) fn run_group(
    program: &mut Program,
    budget: &mut Budget,
    counts: &CallCounts,
    members: &[FuncId],
    served: crate::Served,
) -> bool {
    let mut made_direct = FxHashMap::default();
    for m in members {
        if let Some(callees) = budget.made_direct.remove(m) {
            made_direct.insert(*m, callees);
        }
    }
    let mut state = State::new(program, counts, made_direct);
    let mut changed = false;
    for &caller in members {
        changed |= visit(program, caller, &mut state, budget, served);
    }
    changed
}

/// The call graph's facts the inliner reads ([`decide`](super::decide)): per function, its call sites, whether its
/// address is taken, whether it is recursive and its SCC. Taken when a round starts ([`run`](super::run)), or
/// once for the whole program ([`run_group`]), and not updated as bodies are copied (`call_sites`).
/// A function added after them (a clone) counts as called more than once and not recursive.
pub(crate) struct CallCounts {
    recursive: Vec<bool>,
    /// Per function, whether it calls itself directly.
    calls_itself: Vec<bool>,
    /// Per function, its SCC.
    scc_of: Vec<usize>,
    /// Count of direct call sites per function. Not updated as bodies are copied: a live count
    /// depends on which callers were visited first (a callee's second caller found it called once
    /// after the first inlined it), and the visit order moves with code anywhere in the program,
    /// so an edit of the entry file changed what library functions inlined (#2943), and their
    /// optimized code could not be reused from the build cache.
    call_sites: Vec<u32>,
    address_taken: Vec<bool>,
}

impl CallCounts {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "for the group-at-a-time driver (`VELT_OPT_BOTTOM_UP`), next"
        )
    )]
    pub(crate) fn of(program: &Program) -> CallCounts {
        CallCounts::with_sccs(program).0
    }

    /// Whether `f` is called at one site only, and its address is not taken.
    pub(super) fn once(&self, f: usize) -> bool {
        self.call_sites.get(f) == Some(&1) && self.address_taken.get(f) == Some(&false)
    }

    pub(super) fn recursive(&self, f: usize) -> bool {
        self.recursive.get(f).copied().unwrap_or(false)
    }

    pub(super) fn calls_itself(&self, f: usize) -> bool {
        self.calls_itself.get(f).copied().unwrap_or(false)
    }

    pub(super) fn scc_of(&self, f: usize) -> Option<usize> {
        self.scc_of.get(f).copied()
    }

    /// With the SCCs bottom-up.
    pub(super) fn with_sccs(program: &Program) -> (CallCounts, Vec<Vec<FuncId>>) {
        let graph = CallGraph::of(program);
        let mut scc_of = vec![0usize; program.funcs.len()];
        let sccs = graph.sccs_bottom_up();
        for (i, scc) in sccs.iter().enumerate() {
            for f in scc {
                scc_of[f.0 as usize] = i;
            }
        }
        let calls_itself: Vec<bool> = (0..program.funcs.len())
            .map(|f| graph.callees[f].contains(&FuncId(f as u32)))
            .collect();
        let recursive = (0..program.funcs.len())
            .map(|f| sccs[scc_of[f]].len() > 1 || calls_itself[f])
            .collect();
        let counts = CallCounts {
            recursive,
            calls_itself,
            scc_of,
            call_sites: graph.call_sites,
            address_taken: graph.address_taken,
        };
        (counts, sccs)
    }
}
