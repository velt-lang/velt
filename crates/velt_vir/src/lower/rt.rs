//! The externs lowering calls by kind rather than by name: the allocator
//! (`docs/internals/contracts/rt_abi.md`). The executor in Velt's jobs are not externs: lowering
//! calls its hooks for them (job.rs, sched.rs).

use crate::vir::Ty;

/// An extern lowering calls by kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rt {
    Alloc,
    Realloc,
    Free,
}

impl Rt {
    /// The extern's (symbol, params, ret, noreturn). `bool` is passed as VIR `Bool` (one byte,
    /// 0/1).
    pub(super) fn sig(self) -> (&'static str, Vec<Ty>, Ty, bool) {
        use Ty::*;
        match self {
            Rt::Alloc => ("velt_heap_alloc", vec![U64, U64], Ptr, false),
            Rt::Realloc => ("velt_heap_realloc", vec![Ptr, U64, U64, U64], Ptr, false),
            Rt::Free => ("velt_heap_free", vec![Ptr, U64, U64], Unit, false),
        }
    }
}
