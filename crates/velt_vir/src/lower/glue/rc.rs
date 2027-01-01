//! The reference count of a `Shared<T>` box (its first word), changed inline: an atomic add or
//! subtract the backends emit as an instruction (`velt_atomic_*`, crate::atomic), with the
//! orderings of Rust's `Arc` (#2196).
//!
//! - Another reference adds 1, Relaxed: the new owner got the box from an owner that holds a
//!   reference, so nothing has to be ordered against it. A count past `isize::MAX` stops the
//!   program (`panic: reference count overflow`, exit 101), as a count that wraps would free a
//!   box still in use.
//! - Dropping a reference subtracts 1, Release, so this owner's writes to the value come before
//!   the count goes down. The owner that takes it to 0 then runs an Acquire fence, so every other
//!   owner's writes come before it drops the value and frees the box.

use crate::atomic::{AtomicCall, Order, Rmw};
use crate::lower::work::Work;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Function, Operand, Rvalue, Ty};

/// The largest count another reference may start from (Rust's `Arc`).
const MAX_REFCOUNT: i128 = isize::MAX as i128;

/// The message of a count past [`MAX_REFCOUNT`].
const OVERFLOW_MESSAGE: &str = "reference count overflow";

impl<'c, 'h> FnLower<'c, 'h> {
    /// Another reference to the box at `ptr` (not null).
    pub(in crate::lower) fn rc_inc(&mut self, ptr: Operand) {
        let add = AtomicCall::Rmw {
            op: Rmw::Add,
            bits: 64,
            order: Order::Relaxed,
        };
        let old = self.atomic_call(add, vec![ptr, cint(1, Ty::U64)]);
        let limit = cint(MAX_REFCOUNT, Ty::U64);
        let over = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, old, limit));
        let (fits, past) = (self.new_block(), self.new_block());
        self.branch(over, past, fits);
        self.switch_to(past);
        let f = self.cx.func(Work::RcOverflow);
        self.call(vir::Callee::Func(f), vec![], None, false);
        self.terminate(vir::Terminator::Unreachable);
        self.switch_to(fits);
    }

    /// Drops one reference to the box at `ptr` (not null): goes on in the current block when
    /// it was the last one (after the Acquire fence: the caller drops the value and frees the
    /// box), else jumps to `kept`.
    pub(in crate::lower) fn rc_dec(&mut self, ptr: Operand, kept: vir::BlockId) {
        let sub = AtomicCall::Rmw {
            op: Rmw::Sub,
            bits: 64,
            order: Order::Release,
        };
        let old = self.atomic_call(sub, vec![ptr, cint(1, Ty::U64)]);
        let last = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, old, cint(1, Ty::U64)));
        self.when(last, kept);
        self.atomic_call(AtomicCall::Fence(Order::Acquire), vec![]);
    }

    /// One more reference to the (non-null) counted object `p` of a class whose objects count
    /// atomically (module_state/atomic_class.rs).
    pub(in crate::lower) fn retain_atomic(&mut self, p: Operand) {
        let at = self.count_addr(p);
        self.rc_inc(at);
    }

    /// One reference less to such an object: `last` runs (and must free it) when it was the only one.
    pub(in crate::lower) fn release_atomic(&mut self, p: Operand, last: impl FnOnce(&mut Self)) {
        let at = self.count_addr(p);
        let join = self.new_block();
        self.rc_dec(at, join);
        last(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// Is the one reference `p` the only one to such an object?
    pub(in crate::lower) fn unique_atomic(&mut self, p: Operand) -> Operand {
        let at = self.count_addr(p);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Acquire,
        };
        let n = self.atomic_call(load, vec![at]);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, n, cint(1, Ty::U64)))
    }

    /// `()`: the panic of a reference count past [`MAX_REFCOUNT`] (never returns, so the check
    /// at each new reference stays a compare and a branch).
    pub(in crate::lower) fn build_rc_overflow(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.panic_msg(OVERFLOW_MESSAGE);
        lw.terminate(vir::Terminator::Unreachable);
        let mut f = lw.finish("_Grc_overflow".into(), vec![], Ty::Unit);
        f.inline = vir::Inline::Never;
        f
    }
}
