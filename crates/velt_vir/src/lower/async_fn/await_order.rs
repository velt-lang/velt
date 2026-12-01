//! Whole-program check for the `await` steps (suspend.rs `await_step`): every `await` reads the
//! task's await word and takes a microtask step when it is not 0 (velt_rt local/micro.rs). The
//! word only becomes non-0 through the runtime functions below: a started promise's first run,
//! a `then` callback or `queueMicrotask` (`velt_rt_microtask`), a `resolve` called later
//! (`velt_rt_latch_open`), and the combinators that run or detach their losers. A program that
//! calls none of them can never observe a step, so `lower_program` lowers it once more without
//! any step code: `await`-only code compiles exactly as it did before the steps.

use crate::vir;

/// The runtime functions through which a program can make a task's await word non-0.
pub(crate) const OBSERVERS: &[&str] = &[
    "velt_rt_fut_start",
    "velt_rt_fut_start_rejecting",
    "velt_rt_microtask",
    "velt_rt_latch_open",
    "velt_rt_fut_detach",
    "velt_rt_race",
    "velt_rt_race_ok",
    "velt_rt_all_or_reject",
    INLINE_ALL,
    INLINE_ALL_AWAITS,
];

/// No runtime function: an inline `await Promise.all([…])` (all.rs) raises the word itself around
/// each child's first run, which lowering notes under this name (`Cx::sched_observers`).
pub(crate) const INLINE_ALL: &str = "inline Promise.all";

/// No runtime function: an inline `await Promise.all([…])` an element of which awaits after a
/// child has started. That `await` is of the function holding the join, and it takes a step
/// behind the child's, so the entry keeps its steps beside one (`entry_takes_no_steps`).
pub(crate) const INLINE_ALL_AWAITS: &str = "inline Promise.all with an await";

/// Does `p` take `await` steps that nothing in it can observe? A runtime function is declared
/// only once something calls it or takes its address. Under the executor in Velt the step and the
/// observers are its hooks, which declare no runtime function: `sched` says whether the program
/// takes the steps as the hook, and which of [`OBSERVERS`]' jobs it calls hooks for (#3081).
pub(crate) fn unobservable(p: &vir::Program, sched: (bool, bool)) -> bool {
    let (sched_steps, sched_observed) = sched;
    let declared = |name: &str| p.externs.iter().any(|e| e.symbol == name);
    (declared("velt_rt_await_tick") || sched_steps) && !sched_observed && !calls_observer(p)
}

/// Can the entry's poll function `entry` do without `await` steps, in a program whose only way
/// to make a task's await word non-0 is an inline `Promise.all`'s raise (all.rs; the caller
/// checks the hooks', `sched_steps` says whether the program takes steps as the hook)? Yes when
/// no code of `p` calls a runtime observer and `entry` is only ever its task's root: `velt_main`
/// alone calls it or takes its address (not itself, another function or read-only data). A
/// join raises the word only while its elements are evaluated, inside one poll of its task
/// (from a child's first poll on, lowered before an element that awaits: all.rs), and lowers it
/// before that poll goes on; the root's poll never runs inside another poll of its task, and other
/// tasks have words of their own. So no `await` of the entry's ever sees the word raised by one
/// (a join with an `await` in an element after the first is another observer:
/// `INLINE_ALL_AWAITS`).
pub(crate) fn entry_takes_no_steps(
    p: &vir::Program,
    sched_steps: bool,
    entry: Option<vir::FuncId>,
) -> bool {
    let Some(entry) = entry else { return false };
    let declared = |name: &str| p.externs.iter().any(|e| e.symbol == name);
    if !(declared("velt_rt_await_tick") || sched_steps) || calls_observer(p) {
        return false;
    }
    let target = entry.0 as usize;
    let in_data = (p.statics.iter())
        .any(|s| (s.relocs.iter()).any(|(_, c)| matches!(c, vir::Const::Func(f) if *f == entry)));
    if in_data {
        return false;
    }
    let mut referrers = vec![];
    for (i, f) in p.funcs.iter().enumerate() {
        crate::start_up::each_callee(p, i, &mut |j| {
            if j == target {
                referrers.push(f.symbol.as_str());
            }
        });
    }
    !referrers.is_empty() && referrers.iter().all(|s| *s == "velt_main")
}

/// Does code of `p` outside the executor in Velt call one of [`OBSERVERS`]? The executor's own
/// modules (std/lang/hooks/sched*.velt) call the runtime's latch to wake its workers, which is
/// none of the program's doing: counted, it would keep every program's steps (#3081).
fn calls_observer(p: &vir::Program) -> bool {
    let ids: Vec<u32> = (p.externs.iter().enumerate())
        .filter(|(_, e)| OBSERVERS.contains(&e.symbol.as_str()))
        .map(|(i, _)| i as u32)
        .collect();
    if ids.is_empty() {
        return false;
    }
    let calls = |b: &vir::BasicBlock| matches!(&b.term, vir::Terminator::Call { callee: vir::Callee::Extern(x), .. } if ids.contains(&x.0));
    (p.funcs.iter())
        .filter(|f| !in_executor(&f.symbol))
        .any(|f| f.blocks.iter().any(calls))
}

/// Is `symbol` a function of the executor in Velt: of a std/lang/hooks module whose name starts
/// with `sched` (`_V3stdP4langP5hooksP11sched__wakeN7publish`)?
fn in_executor(symbol: &str) -> bool {
    let Some(rest) = symbol.strip_prefix("_V3stdP4langP5hooksP") else {
        return false;
    };
    rest.trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with("sched")
}
