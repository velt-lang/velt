//! The growth allowances the inliner spends (module docs of `inline`): the program's own code
//! shares one, and every library function has its own.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{FuncId, Program};

use super::{
    cost, level, BUDGET_KNEE, BUDGET_PAST_KNEE, BUDGET_SLACK, GENERATED_GROWTH, GENERATED_SLACK,
    LOCAL_LOOPS, LOCAL_SLACK,
};

/// What is left of a library function's own allowance ([`Budget::own`]). A function other than a
/// reader std generates may grow by its size plus `LOCAL_SLACK` (`any`), and its calls in loops by
/// `LOCAL_LOOPS` more (`in_loops`); a generated reader by `GENERATED_GROWTH` times its size plus
/// `GENERATED_SLACK`, wherever its calls are.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Own {
    pub(super) any: u64,
    pub(super) in_loops: u64,
}

/// Code growth allowances for inlining, shared by all pipeline rounds.
pub(crate) struct Budget {
    /// What is left of the allowance the program's own code shares (not [`local`]).
    pub(super) remaining: u64,
    /// Per library function ([`local`]), what is left of its own allowance, from its first visit
    /// on ([`Budget::enter`]).
    pub(super) own: FxHashMap<FuncId, Own>,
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
    /// The share of its size a library function may grow by for calls outside loops
    /// ([`library_share`]): all of it below `BUDGET_KNEE`, the knee's share past it.
    pub(super) share: (u64, u64),
}

impl Budget {
    /// Allow the program to grow by [`growth_for`] its size.
    pub fn for_program(program: &Program) -> Budget {
        let size: u64 = program.funcs.iter().map(cost).sum();
        Budget {
            remaining: growth_for(size),
            own: FxHashMap::default(),
            set_aside: vec![],
            set_aside_total: 0,
            cycles: FxHashMap::default(),
            brought: FxHashMap::default(),
            hint_origins: FxHashMap::default(),
            made_direct: FxHashMap::default(),
            share: library_share(size),
        }
    }

    /// The share of its size a library function may grow by ([`library_share`]): what every
    /// library function's allowance reads of the whole program, which the optimized-VIR cache's
    /// keys cover (#2943).
    pub(crate) fn library_share(&self) -> (u64, u64) {
        self.share
    }

    /// Whether calls of `callee` came into a loop of `caller` with an inlined body (in an earlier
    /// round, or inherited from a callee it inlined).
    pub(super) fn was_brought(&self, caller: FuncId, callee: FuncId) -> bool {
        (self.brought.get(&caller)).is_some_and(|b| b.contains(&callee))
    }

    /// What the caller being visited may still be charged for a call (in a loop or not,
    /// `in_loop`): a library function's own allowance ([`local`]), else what no caller still to
    /// come has set aside.
    pub(super) fn room(&self, caller: FuncId, local: bool, in_loop: bool) -> u64 {
        if local {
            let own = self.own.get(&caller).copied().unwrap_or_default();
            return own.any + if in_loop { own.in_loops } else { 0 };
        }
        (self.remaining.checked_sub(self.set_aside_total))
            .expect("ICE: inline budget set aside more than is left")
    }

    /// Library function `caller` ([`local`]) of size `size`, a reader std generated for the
    /// program's types or not (`generated`), is visited: on its first visit it gets its
    /// allowance.
    pub(super) fn enter(&mut self, caller: FuncId, size: u64, generated: bool) {
        let allowance = match generated {
            true => Own {
                any: GENERATED_GROWTH * size + GENERATED_SLACK,
                in_loops: 0,
            },
            false => Own {
                any: size * self.share.0 / self.share.1 + LOCAL_SLACK,
                in_loops: LOCAL_LOOPS,
            },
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

    /// Charge the caller being visited `size` for a call (in a loop or not, `in_loop`; at most
    /// [`Budget::room`]). A library function's call in a loop spends what it has for calls in
    /// loops first.
    pub(super) fn charge(&mut self, caller: FuncId, local: bool, size: u64, in_loop: bool) {
        if !local {
            self.remaining -= size;
            return;
        }
        let own = self.own.entry(caller).or_default();
        let from_loops = if in_loop { size.min(own.in_loops) } else { 0 };
        own.in_loops -= from_loops;
        own.any = own.any.saturating_sub(size - from_loops);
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

/// The growth a program of `size` (the sum of its functions' `cost`) may have: its size up to
/// `BUDGET_KNEE`, a `BUDGET_PAST_KNEE` share of the rest, plus `BUDGET_SLACK` (module docs).
pub(super) fn growth_for(size: u64) -> u64 {
    let past = size.saturating_sub(BUDGET_KNEE);
    size.min(BUDGET_KNEE) + past * BUDGET_PAST_KNEE.0 / BUDGET_PAST_KNEE.1 + BUDGET_SLACK
}

/// The share of its size a library function of a program of `size` may grow by for calls outside
/// loops (numerator, denominator): all of it up to `BUDGET_KNEE`; past it, the share
/// [`growth_for`] gives the whole program, at the program's size rounded down to a power of two
/// times `BUDGET_KNEE`. The library's code then grows by about what the knee lets the program
/// grow by (without it, examples/http_hello's optimized VIR held 23% more statements than with
/// one shared budget, and its warm release build retired 20% more instructions), and an edit of
/// the program changes the share only when it doubles or halves the program's size, so the
/// library's functions and their codegen units stay the same across edits (module docs).
pub(super) fn library_share(size: u64) -> (u64, u64) {
    if size <= BUDGET_KNEE {
        return (1, 1);
    }
    let mut at = BUDGET_KNEE;
    while at <= size / 2 {
        at *= 2;
    }
    let past = at - BUDGET_KNEE;
    (
        BUDGET_KNEE + past * BUDGET_PAST_KNEE.0 / BUDGET_PAST_KNEE.1,
        at,
    )
}
