//! The program-wide growth allowance the inliner spends (module docs of `inline`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{FuncId, Program};

use super::{cost, level, BUDGET_KNEE, BUDGET_PAST_KNEE, BUDGET_SLACK};

/// Program-wide code growth allowance for inlining, shared by all pipeline rounds.
pub(crate) struct Budget {
    pub(super) remaining: u64,
    /// Per caller, what is set aside for it this round until it is visited (module docs).
    pub(super) set_aside: Vec<u64>,
    /// The sum of `set_aside`: what callers still to come may spend before any other.
    pub(super) set_aside_total: u64,
    /// Per caller, recursive functions it has a copy of (inlined into it, directly or within
    /// another callee's body): their cycles are not inlined into it again (module docs).
    pub(super) cycles: FxHashMap<FuncId, Vec<FuncId>>,
    /// Per caller, the callees whose calls came into its loops with an inlined body: in later
    /// rounds, where every block is the caller's own, their calls keep the nested limit
    /// (`NESTED_LOOP_COST`, module docs).
    pub(super) brought: FxHashMap<FuncId, FxHashSet<FuncId>>,
    /// Per hinting function and hinted callee, the functions whose lowering set the hints it
    /// carries (`hints::settle`): only hints that inlining brought into a function have one.
    pub(crate) hint_origins: FxHashMap<(FuncId, FuncId), Vec<FuncId>>,
    /// Per caller, the callees of calls the round before made direct through the known vtables of
    /// objects it would replace but for them (`heap_sroa::devirt`): the next round inlines them
    /// without charging the budget (module docs). Taken by that round.
    pub(crate) made_direct: FxHashMap<FuncId, Vec<FuncId>>,
}

impl Budget {
    /// Allow the program to grow by [`growth_for`] its size.
    pub fn for_program(program: &Program) -> Budget {
        let size: u64 = program.funcs.iter().map(cost).sum();
        Budget {
            remaining: growth_for(size),
            set_aside: vec![],
            set_aside_total: 0,
            cycles: FxHashMap::default(),
            brought: FxHashMap::default(),
            hint_origins: FxHashMap::default(),
            made_direct: FxHashMap::default(),
        }
    }

    /// Whether calls of `callee` came into a loop of `caller` with an inlined body (in an earlier
    /// round, or inherited from a callee it inlined).
    pub(super) fn was_brought(&self, caller: FuncId, callee: FuncId) -> bool {
        (self.brought.get(&caller)).is_some_and(|b| b.contains(&callee))
    }

    /// What the caller being visited may still be charged: what no caller still to come has set
    /// aside.
    pub(super) fn room(&self) -> u64 {
        (self.remaining.checked_sub(self.set_aside_total))
            .expect("ICE: inline budget set aside more than is left")
    }

    /// `caller` is visited: what is set aside for it is its to spend.
    pub(super) fn visit(&mut self, caller: FuncId) {
        if let Some(mine) = self.set_aside.get_mut(caller.0 as usize) {
            self.set_aside_total -= *mine;
            *mine = 0;
        }
    }

    /// Charge the caller being visited `size` (at most [`Budget::room`]).
    pub(super) fn charge(&mut self, size: u64) {
        self.remaining -= size;
    }

    /// Start a round whose callers want `wants` (one entry per caller): what is set aside for
    /// each, up to the level that shares what is left among them (module docs).
    pub(super) fn share(&mut self, wants: Vec<u64>) {
        let cap = level(&wants, self.remaining).unwrap_or(u64::MAX);
        self.set_aside = wants.into_iter().map(|w| w.min(cap)).collect();
        self.set_aside_total = self.set_aside.iter().sum();
        // At most what is left: the level is rounded down.
        debug_assert!(
            self.set_aside_total <= self.remaining,
            "ICE: set aside more than is left"
        );
    }
}

/// The growth a program of `size` (the sum of its functions' `cost`) may have: its size up to
/// `BUDGET_KNEE`, a `BUDGET_PAST_KNEE` share of the rest, plus `BUDGET_SLACK` (module docs).
pub(super) fn growth_for(size: u64) -> u64 {
    let past = size.saturating_sub(BUDGET_KNEE);
    size.min(BUDGET_KNEE) + past * BUDGET_PAST_KNEE.0 / BUDGET_PAST_KNEE.1 + BUDGET_SLACK
}
