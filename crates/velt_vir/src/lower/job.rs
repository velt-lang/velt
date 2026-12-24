//! The jobs of the executor in Velt (std/lang/hooks/sched*.velt) that lowering asks for by kind:
//! each is a call of one of its hooks (sched.rs `sched_job`), never an extern.

use crate::vir::Ty;

/// A job of the executor in Velt, done through its hook (sched.rs `sched_job`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Job {
    /// What `console.log` shows of a promise: pending, fulfilled or rejected.
    FutPeek,
    /// The identity of a promise (`===`, keys; #1682).
    FutId,
    /// A converted promise stands for the promise it wraps (#1682).
    FutAlias,
    /// The holders shared meanwhile are a converted promise's views (#1682).
    FutViews,
    /// A promise's state boxed on the heap.
    FutBox,
    /// A boxed promise started now (eager promises).
    FutStart,
    /// [`Job::FutStart`], whose rejection nothing may handle yet.
    FutStartRejecting,
    /// A started promise nobody awaits any more runs on alone.
    FutDetach,
    /// A promise handed to another task.
    FutTransfer,
    /// The started promises of a combinator's array are handled.
    FutsHandled,
    Race,
    RaceOk,
    /// A stored `yieldNow()`.
    YieldNowFut,
    /// The microtask step of `await`.
    AwaitTick,
    /// The same of an inline `Promise.all`'s reaction, or its mark (`(cx, mark, settled)`).
    AllTick,
    /// Did another input of it reject before the one that rejects now (`(i, j, wraps)`)?
    AllBehind,
    AwaitReady,
    Sleep,
    All,
    AllWithDrop,
    AllOrReject,
    /// Hand the root of `main` to the turns a JS host drives (entry.rs).
    HostMain,
    /// The leaf of a host promise (async host functions).
    HostPromise,
    /// The worker the next spawn runs on (`spawn(p, { worker })`).
    SpawnTarget,
}

impl Job {
    /// The VIR type of the result (`Unit` for a job with none).
    pub(super) fn ret(self) -> Ty {
        use Ty::*;
        match self {
            Job::FutPeek => U8,
            Job::FutId => U64,
            Job::AwaitTick | Job::AllTick => U64,
            Job::AwaitReady | Job::AllBehind => U32,
            Job::FutBox
            | Job::Race
            | Job::RaceOk
            | Job::YieldNowFut
            | Job::Sleep
            | Job::All
            | Job::AllWithDrop
            | Job::AllOrReject
            | Job::HostPromise => Ptr,
            Job::FutAlias
            | Job::FutViews
            | Job::FutStart
            | Job::FutStartRejecting
            | Job::FutDetach
            | Job::FutTransfer
            | Job::FutsHandled
            | Job::HostMain
            | Job::SpawnTarget => Unit,
        }
    }
}
