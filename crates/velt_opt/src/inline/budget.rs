//! The growth allowances the inliner spends (module docs of `inline`): the program's own code
//! shares one, and every library function has its own.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{FuncId, Program};

use super::{cost, level, BUDGET_KNEE, BUDGET_PAST_KNEE, BUDGET_SLACK, LOOP_COST};

/// Growth allowed a library function (`budget::local`).
#[derive(Clone, Copy)]
struct Allowance {
    /// This share of its size for any call (numerator, denominator)...
    share: (u64, u64),
    /// ...and this much more,
    slack: u64,
    /// and this much on top for its calls in loops.
    in_loops: u64,
}
/// In a program up to `BUDGET_KNEE`. Each function's code then grows about as
/// much as it did when the library shared the program's budget, which a large program spent
/// before most of its library was visited: velt_opt's passes after inlining work on that code in
/// every build, warm ones too: with a flat allowance of `LOOP_COST`, examples/apps/todo-api's
/// warm release build retired 7.7% more instructions than with the shared budget. Held to its
/// size plus 120 with nothing more for loops, bench/set_algebra ran 10% more instructions; with
/// 40 for any call (not its size) and `LOOP_COST` in loops, bench/stdport/bigint_keys 5% more;
/// with its size plus 40, bench/async/timers_due_join 3.2% more; with 80, the warm build 3.1%.
/// With `LOOP_COST / 2` in loops, the scheduler's `drain` spent it on its first callees and kept
/// `node.run` a call: bench/async/race_small ran 5.2% more instructions than with `LOOP_COST`.
const IN_SMALL: Allowance = Allowance {
    share: (1, 1),
    slack: 50,
    in_loops: LOOP_COST,
};
/// In a larger program, whose library is most of it. All functions shared one budget there, and a
/// statement more in the entry file changed what library functions inlined: an edit of
/// examples/http_hello's server compiled 4 to 17 of its 26 units again, with allowances one to five, however
/// large they are. With these the program is about as large as with the shared budget, and a server runs
/// about as many instructions a request; with a quarter, 20 and 250 in loops shop-api was 8% larger and
/// 2% faster, and with nothing in loops a server ran 3 to 9% more. What a hot path needs beyond them std
/// marks `@inline`.
const IN_LARGE: Allowance = Allowance {
    share: (1, 8),
    slack: 10,
    in_loops: 100,
};
/// ...and a reader std generates for a program's types (`<generated>/std/…`, `GENERATED_STD`):
/// `GENERATED_GROWTH` times its size plus `GENERATED_SLACK`. Such a reader is the hot loop of the
/// program that asks for it and takes a number reader and a scanner's steps into it (`readJson`
/// of bench/json/parse_object grows to three times its size); held to `LOOP_COST`, that row
/// ran 3% more instructions and bench/json/parse_typed 3.3%.
const GENERATED_GROWTH: u64 = 2;
const GENERATED_SLACK: u64 = 2 * LOOP_COST;

/// What is left of a library function's own allowance ([`Budget::own`]). A function other than a
/// reader std generates may grow by a share of its size and some slack (`any`), and its calls in loops by
/// more (`in_loops`), how much the [`Allowance`] says; a generated reader by `GENERATED_GROWTH` times its
/// size plus `GENERATED_SLACK`, and in a large program by the same share of that, wherever its calls are.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Own {
    pub(super) any: u64,
    pub(super) in_loops: u64,
}

/// Code growth allowances for inlining, shared by all pipeline rounds.
#[cfg_attr(test, derive(Clone))]
pub(crate) struct Budget {
    /// The size the program had.
    pub(crate) program: u64,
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
    /// The program is small, up to `BUDGET_KNEE`: library functions have the larger allowance
    /// (`IN_SMALL`, not `IN_LARGE`), and the program's own find the round's starting call counts
    /// ([`Budget::count_copy`]).
    pub(crate) small: bool,
    /// What the functions dropped after earlier rounds called and took the address of
    /// ([`Budget::note_dropped`]).
    pub(super) dropped: Dropped,
}

#[derive(Default)]
#[cfg_attr(test, derive(Clone))]
pub(super) struct Dropped {
    pub(super) calls: Vec<FuncId>,
    pub(super) addresses: Vec<FuncId>,
}

impl Budget {
    /// Allow the program to grow by [`growth_for`] its size.
    pub fn for_program(program: &Program) -> Budget {
        let sizes = || program.funcs.iter().map(|f| (cost(f), local(f)));
        let size: u64 = sizes().map(|(c, _)| c).sum();
        let small = size <= BUDGET_KNEE;
        // What the program's own code shares: of a large one, for its own size alone, as the library's
        // functions spend none of it.
        let sharing = match small {
            true => size,
            false => sizes().filter(|(_, local)| !local).map(|(c, _)| c).sum(),
        };
        Budget {
            program: size,
            remaining: growth_for(sharing),
            own: FxHashMap::default(),
            set_aside: vec![],
            set_aside_total: 0,
            cycles: FxHashMap::default(),
            brought: FxHashMap::default(),
            hint_origins: FxHashMap::default(),
            made_direct: FxHashMap::default(),
            small,
            dropped: Dropped::default(),
        }
    }

    /// The functions of `program` that aren't `live` lose their bodies now; what they refer to is in
    /// `notes`. Their calls still count as call sites: a large function they shared with one that lives
    /// is not "called once" for their going, and stays a call where it was one (copied into its last
    /// caller, `BTreeMap`'s split of a full node made every insert 5% slower).
    pub(crate) fn note_dropped(
        &mut self,
        program: &Program,
        live: &[bool],
        notes: &(impl velt_vir::notes::Noted + ?Sized),
    ) {
        for (i, f) in program.funcs.iter().enumerate() {
            if !live[i] && f.has_body() {
                let notes = notes.notes(FuncId(i as u32));
                self.dropped.calls.extend(&notes.calls);
                self.dropped.addresses.extend(&notes.addresses);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn dropped_calls(&self) -> &[FuncId] {
        &self.dropped.calls
    }

    /// `clones` were made of functions (original, clone; one made of a clone comes after it): a dropped
    /// function that called the original would call the clone now, as its live copy does. So a clone is
    /// not "called once" either, and stays a function whose own calls the next round specializes.
    pub(crate) fn note_clones(&mut self, clones: impl Iterator<Item = (FuncId, FuncId)>) {
        for (original, clone) in clones {
            let calls = &mut self.dropped.calls;
            if calls.contains(&original) && !calls.contains(&clone) {
                calls.push(clone);
            }
        }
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
        let Allowance {
            share: (part, of),
            slack,
            in_loops,
        } = if self.small { IN_SMALL } else { IN_LARGE };
        let allowance = match generated {
            true => Own {
                any: (GENERATED_GROWTH * size + GENERATED_SLACK) * part / of,
                in_loops: 0,
            },
            false => Own {
                any: size * part / of + slack,
                in_loops,
            },
        };
        self.own.entry(caller).or_insert(allowance);
    }

    /// `body`, a copy of `callee`, was inlined: in a large program `call_sites` (the round's counts) are
    /// kept live for the program's own code, whose budget is shared and whose inlining follows the visit
    /// order anyway, so a callee's later caller finds it called once and inlines it whatever its size. In a
    /// small one, and for library code in any (`State::starting_sites`), they stay the round's starting
    /// counts, which are the same in every build.
    pub(super) fn count_copy(
        &self,
        call_sites: &mut [u32],
        callee: FuncId,
        body: &velt_vir::vir::Function,
    ) {
        if self.small {
            return;
        }
        if let Some(n) = call_sites.get_mut(callee.0 as usize) {
            *n = n.saturating_sub(1);
        }
        for nested in super::direct_calls(body) {
            if let Some(n) = call_sites.get_mut(nested.0 as usize) {
                *n += 1;
            }
        }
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
