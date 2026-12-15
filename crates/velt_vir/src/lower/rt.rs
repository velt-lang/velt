//! What lowering calls outside the function it lowers by kind rather than by name: the allocator
//! and the math functions, which are externs (`docs/internals/contracts/rt_abi.md`), and the jobs
//! of the executor in Velt (std/lang/hooks/sched*.velt), which lowering does through its hooks
//! (sched.rs) and which never become externs.

use crate::math::MathOp;
use crate::vir::Ty;

/// An extern lowering calls, or a job of the executor in Velt ([`Rt::is_sched`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rt {
    Alloc,
    Realloc,
    Free,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Trunc,
    FAbs,
    // The executor's jobs (sched.rs `sched_rt`).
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
    /// [`Rt::FutStart`], whose rejection nothing may handle yet.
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

impl Rt {
    /// Is this a job of the executor in Velt, which lowering calls a hook for (sched.rs) and
    /// never an extern?
    pub(super) fn is_sched(self) -> bool {
        !matches!(
            self,
            Rt::Alloc
                | Rt::Realloc
                | Rt::Free
                | Rt::Sqrt
                | Rt::Floor
                | Rt::Ceil
                | Rt::Round
                | Rt::Trunc
                | Rt::FAbs
        )
    }

    /// The extern's (symbol, params, ret, noreturn). `bool` is passed as VIR `Bool` (one byte,
    /// 0/1).
    pub(super) fn sig(self) -> (&'static str, Vec<Ty>, Ty, bool) {
        use Ty::*;
        let math = |op: MathOp| {
            let (params, ret) = op.signature();
            (op.symbol(), params.to_vec(), ret, false)
        };
        match self {
            Rt::Alloc => ("velt_heap_alloc", vec![U64, U64], Ptr, false),
            Rt::Realloc => ("velt_heap_realloc", vec![Ptr, U64, U64, U64], Ptr, false),
            Rt::Free => ("velt_heap_free", vec![Ptr, U64, U64], Unit, false),
            Rt::Sqrt => math(MathOp::Sqrt),
            Rt::Floor => math(MathOp::Floor),
            Rt::Ceil => math(MathOp::Ceil),
            Rt::Round => math(MathOp::Round),
            Rt::Trunc => math(MathOp::Trunc),
            Rt::FAbs => math(MathOp::Abs),
            job => crate::lower::ice(format_args!(
                "{job:?} is the executor's job, done through its hooks: it has no extern"
            )),
        }
    }

    /// The VIR type of the result.
    pub(super) fn ret(self) -> Ty {
        use Ty::*;
        match self {
            Rt::FutPeek => U8,
            Rt::FutId => U64,
            Rt::AwaitTick => U64,
            Rt::AwaitReady => U32,
            Rt::FutBox
            | Rt::Race
            | Rt::RaceOk
            | Rt::YieldNowFut
            | Rt::Sleep
            | Rt::All
            | Rt::AllWithDrop
            | Rt::AllOrReject
            | Rt::HostPromise => Ptr,
            Rt::FutAlias
            | Rt::FutViews
            | Rt::FutStart
            | Rt::FutStartRejecting
            | Rt::FutDetach
            | Rt::FutTransfer
            | Rt::FutsHandled
            | Rt::HostMain
            | Rt::SpawnTarget => Unit,
            _ => self.sig().2,
        }
    }
}
