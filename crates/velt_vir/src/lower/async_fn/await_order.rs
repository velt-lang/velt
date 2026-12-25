//! Whole-program check for the `await` steps (suspend.rs `await_step`): every `await` reads the
//! task's await word and takes a microtask step when it is not 0 (std/lang/hooks/sched_micro.velt).
//! The word only becomes non-0 through the executor's jobs below: a started promise's first run,
//! a `then` callback or `queueMicrotask` (`velt_sched_microtask`), a `resolve` called later
//! (`velt_sched_latch_open`), and the combinators that run or detach their losers. A program that
//! does none of them can never observe a step, so `lower_program` lowers it without any step code:
//! `await`-only code compiles exactly as it did before the steps. It leaves them out from the
//! first pass on that follows one in which nothing observed them (`Cx::steps_unobserved`), checks
//! that with the complete program, and lowers it once more, with the steps, where a later pass
//! brought an observer. A program without such a pass is lowered once more without them.

use super::super::Cx;
use crate::vir;

/// The executor's jobs through which a program can make a task's await word non-0, as lowering
/// notes them (`Cx::sched_observers`): std's two externs by their names (lowering calls the
/// executor's hooks for them, sched.rs `sched_extern`), the others by what they do.
pub(crate) const OBSERVERS: &[&str] = &[
    START,
    START_REJECTING,
    "velt_sched_microtask",
    "velt_sched_latch_open",
    DETACH,
    RACE,
    RACE_OK,
    ALL_OR_REJECT,
    INLINE_ALL,
    INLINE_ALL_AWAITS,
];

/// A boxed promise started at once (eager promises).
pub(crate) const START: &str = "a promise started";
/// A started promise whose rejection nothing may handle yet.
pub(crate) const START_REJECTING: &str = "a promise started, rejecting";
/// A started promise nobody awaits any more, running on alone.
pub(crate) const DETACH: &str = "a promise detached";
/// `Promise.race`, whose losers run on.
pub(crate) const RACE: &str = "Promise.race";
/// `Promise.any`'s race, the first fulfilled one winning.
pub(crate) const RACE_OK: &str = "Promise.any";
/// `Promise.all` that rejects at the first rejection, its other promises running on.
pub(crate) const ALL_OR_REJECT: &str = "Promise.all rejecting early";

/// Not a job of the executor: an inline `await Promise.all([…])` (all.rs) raises the word itself around
/// each child's first run, which lowering notes under this name (`Cx::sched_observers`).
pub(crate) const INLINE_ALL: &str = "inline Promise.all";

/// Not a job of the executor: an inline `await Promise.all([…])` an element of which awaits after a
/// child has started. That `await` is of the function holding the join, and it takes a step
/// behind the child's, so the entry keeps its steps beside one (`entry_takes_no_steps`).
pub(crate) const INLINE_ALL_AWAITS: &str = "inline Promise.all with an await";

impl Cx<'_> {
    /// Does the pass so far do one of [`OBSERVERS`]' jobs, or declare an extern that does?
    pub(in crate::lower) fn observes_steps(&self) -> bool {
        !self.sched_observers.is_empty()
            || (OBSERVERS.iter()).any(|s| self.extern_map.contains_key(*s))
    }

    /// Has the pass taken `await` steps that nothing of it observes? Known before the counted
    /// types are complete: which of the jobs a program does is in its source, not in how its
    /// values are held. The pass that completes them checks it all the same (`observes_steps`).
    pub(in crate::lower) fn steps_unobserved(&self) -> bool {
        self.sched_steps && !self.observes_steps()
    }
}

/// Does `p` take `await` steps that nothing in it can observe? The step and the observers are
/// the executor's hooks: `sched` says whether the program takes the steps, and whether it calls
/// hooks for one of [`OBSERVERS`]' jobs (#3081). A `declare c` of one of std's two externs is a
/// call of it, which observes too.
pub(crate) fn unobservable(p: &vir::Program, sched: (bool, bool)) -> bool {
    let (sched_steps, sched_observed) = sched;
    sched_steps && !sched_observed && !calls_observer(p)
}

/// Can the entry's poll function `entry` do without `await` steps, in a program whose only way
/// to make a task's await word non-0 is an inline `Promise.all`'s raise (all.rs; the caller
/// checks the hooks', `sched_steps` says whether the program takes steps)? Yes when no code of
/// `p` calls an observer extern and `entry` is only ever its task's root: `velt_main`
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
    if !sched_steps || calls_observer(p) {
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

/// Does code of `p` call one of [`OBSERVERS`]?
fn calls_observer(p: &vir::Program) -> bool {
    let ids: Vec<u32> = (p.externs.iter().enumerate())
        .filter(|(_, e)| OBSERVERS.contains(&e.symbol.as_str()))
        .map(|(i, _)| i as u32)
        .collect();
    if ids.is_empty() {
        return false;
    }
    let calls = |b: &vir::BasicBlock| matches!(&b.term, vir::Terminator::Call { callee: vir::Callee::Extern(x), .. } if ids.contains(&x.0));
    // A function kept from an earlier build has a block that names them (keep/versions.rs).
    let names = |b: &vir::BasicBlock| {
        b.stmts.iter().any(|s| {
            matches!(s, vir::Stmt::Assign(_, vir::Rvalue::Use(vir::Operand::Const(vir::Const::Extern(x), _))) if ids.contains(&x.0))
        })
    };
    let any = |f: &vir::Function| f.blocks.iter().any(|b| calls(b) || names(b));
    p.funcs.iter().any(any)
}
