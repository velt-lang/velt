//! The growth allowances the inliner spends (module docs of `inline`): the program's own code
//! shares one, and every library function has its own.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{FuncId, Program};

use super::{cost, level, BUDGET_SLACK, GENERATED_GROWTH, GENERATED_SLACK, LOCAL_SLACK};

/// Code growth allowances for inlining, shared by all pipeline rounds.
pub(crate) struct Budget {
    /// What is left of the allowance the program's own code shares (not [`local`]).
    pub(super) remaining: u64,
    /// Per library function ([`local`]), what is left of its own allowance, from its first visit
    /// on: `LOCAL_SLACK` (a generated reader: `GENERATED_GROWTH` times its size then, plus
    /// `GENERATED_SLACK`).
    pub(super) own: FxHashMap<FuncId, u64>,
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
    /// Allow the program to double in size, plus `BUDGET_SLACK`.
    pub fn for_program(program: &Program) -> Budget {
        let size: u64 = program.funcs.iter().map(cost).sum();
        Budget {
            remaining: size + BUDGET_SLACK,
            own: FxHashMap::default(),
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

    /// What the caller being visited may still be charged: a library function's own allowance
    /// ([`local`]), else what no caller still to come has set aside.
    pub(super) fn room(&self, caller: FuncId, local: bool) -> u64 {
        if local {
            return self.own.get(&caller).copied().unwrap_or(0);
        }
        (self.remaining.checked_sub(self.set_aside_total))
            .expect("ICE: inline budget set aside more than is left")
    }

    /// Library function `caller` ([`local`]) of size `size`, a reader std generated for the
    /// program's types or not (`generated`), is visited: on its first visit it gets its
    /// allowance.
    pub(super) fn enter(&mut self, caller: FuncId, size: u64, generated: bool) {
        let allowance = match generated {
            true => GENERATED_GROWTH * size + GENERATED_SLACK,
            false => LOCAL_SLACK,
        };
        self.own.entry(caller).or_insert(allowance);
    }

    /// `caller` is visited: what is set aside for it is its to spend.
    pub(super) fn visit(&mut self, caller: FuncId) {
        if let Some(mine) = self.set_aside.get_mut(caller.0 as usize) {
            self.set_aside_total -= *mine;
            *mine = 0;
        }
    }

    /// Charge the caller being visited `size` (at most [`Budget::room`]).
    pub(super) fn charge(&mut self, caller: FuncId, local: bool, size: u64) {
        match local {
            true => {
                let own = self.own.entry(caller).or_insert(0);
                *own = own.saturating_sub(size);
            }
            false => self.remaining -= size,
        }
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

/// Does `func` spend an allowance of its own ([`Budget::own`]) instead of the one the program's
/// own code shares? Every function but the root module's (`velt_vir::mangle::is_root_module`) and
/// `velt_main`: std's, a package's, another module's and glue. What is inlined into it then
/// depends on it and its callees only, not on how much of a shared allowance the rest of the
/// program spent first, so it comes out the same in every build of the program and an edit of the
/// entry file leaves the library's code, and its codegen units, as they were (#2943).
pub(crate) fn local(func: &velt_vir::vir::Function) -> bool {
    let s = &func.symbol;
    s.starts_with("_G")
        || s.starts_with("std_")
        || s.starts_with(super::GENERATED_STD)
        || (s.starts_with("_V") && !velt_vir::mangle::is_root_module(s))
}
