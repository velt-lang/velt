//! An `RwLock`'s reads and writes and read mode's calls (#2196 C3, C4): on a native target std's
//! hooks (std/lang/hooks/rw_read.velt, rw_write.velt, read_mode.velt), which sema demanded for a
//! program that makes an `RwLock` (`Construct::RwLock`); a wasm build keeps velt_rt_wasm's
//! one-thread copies (#4079). Each call site names the runtime call it lowers ([`Rt`]), and this
//! picks the hook: their arguments are the runtime's, an address passed as a `usize`.

use crate::lower::hook_calls::{self as hooks, ty, Call, Construct, HookTy};
use crate::lower::rt::Rt;
use crate::lower::{cint, ice, FnLower};
use crate::vir::{Operand, Place, Rvalue, Ty};
use velt_common::std_hooks::hook_index;

impl FnLower<'_, '_> {
    /// The call `r` (an `RwLock` or read-mode one) with `args`, its result to `dest`.
    pub(super) fn rw_call(&mut self, r: Rt, args: Vec<Operand>, dest: Option<Place>) {
        if !self.std_sched() {
            return self.call_rt(r, args, dest);
        }
        if !self.cx.hir.hooks_demanded.contains(hook_index::lk_mode) {
            return self.rw_without_lock(r, args, dest);
        }
        let c = Construct::RwLock;
        let mut a = args.into_iter();
        let mut word = |lw: &mut Self| {
            let op = a
                .next()
                .unwrap_or_else(|| ice("an RwLock call without its arguments"));
            ty::USize::arg(lw.as_usize(op))
        };
        match r {
            Rt::RwLockRead => {
                let (p, how) = (word(self), word(self));
                let call = hooks::rw_read(self, c, p, how);
                put(self, call, dest);
            }
            Rt::RwLockWrite => {
                let (p, reader) = (word(self), word(self));
                let call = hooks::rw_write(self, c, p, reader);
                put(self, call, dest);
            }
            Rt::RwLockReadUnlock => {
                let (p, how) = (word(self), word(self));
                hooks::rw_read_unlock(self, c, p, how).emit(self);
            }
            Rt::RwLockWriteUnlock => {
                let (p, reader) = (word(self), word(self));
                hooks::rw_write_unlock(self, c, p, reader).emit(self);
            }
            Rt::LkKeptAgain => {
                let o = word(self);
                let call = hooks::lk_kept_again(self, c, o);
                put(self, call, dest);
            }
            Rt::LkKeptBefore => {
                let o = word(self);
                let call = hooks::lk_kept_before(self, c, o);
                put(self, call, dest);
            }
            Rt::LkLeaveTo => {
                let levels = a
                    .next()
                    .unwrap_or_else(|| ice("lkLeaveTo without its levels"));
                let call = hooks::lk_leave_to(self, c, ty::U64::arg(levels));
                put(self, call, dest);
            }
            Rt::LkMode => {
                let call = hooks::lk_mode(self, c);
                put(self, call, dest);
            }
            _ => self.rw_call_void(r, a.collect()),
        }
    }

    /// The call `r` in a program sema demanded no `RwLock` hooks for: one that makes no `RwLock`
    /// and reads none, so no thread is ever in read mode. Read mode's calls are what they do
    /// outside it: nothing, `lkMode` and the kept answers 0, `lkLeaveTo` the levels it is given
    /// (what its caller puts back). A read or write there is an internal error: only an `RwLock`
    /// reaches one, and the native runtime has none.
    fn rw_without_lock(&mut self, r: Rt, args: Vec<Operand>, dest: Option<Place>) {
        let value = match r {
            Rt::RwLockRead | Rt::RwLockWrite | Rt::RwLockReadUnlock | Rt::RwLockWriteUnlock => {
                ice("an RwLock read or write in a program sema demanded no RwLock hooks for")
            }
            Rt::LkMode | Rt::LkKeptAgain | Rt::LkKeptBefore => cint(0, Ty::U8),
            Rt::LkLeaveTo => {
                (args.into_iter().next()).unwrap_or_else(|| ice("lkLeaveTo without its levels"))
            }
            _ => return,
        };
        if let Some(d) = dest {
            self.assign(d, Rvalue::Use(value));
        }
    }

    /// The read-mode calls without a result.
    fn rw_call_void(&mut self, r: Rt, args: Vec<Operand>) {
        let c = Construct::RwLock;
        let mut a = args.into_iter();
        let mut next = || {
            a.next()
                .unwrap_or_else(|| ice("a read-mode call without its arguments"))
        };
        let (x, y, z, w) = match r {
            Rt::LkWrite | Rt::LkKeepMade => (Some(next()), None, None, None),
            Rt::FreeAfterReads => (Some(next()), Some(next()), None, None),
            Rt::LkShareMade => (Some(next()), Some(next()), Some(next()), None),
            Rt::LkLeave => (Some(next()), Some(next()), Some(next()), Some(next())),
            Rt::XferKeepShared => (None, None, None, Some(next())),
            _ => ice("rw_call of a call that is no RwLock or read-mode call"),
        };
        let u = |lw: &mut Self, op: Option<Operand>| {
            let op = op.unwrap_or_else(|| ice("a read-mode call without its arguments"));
            ty::USize::arg(lw.as_usize(op))
        };
        match r {
            Rt::LkWrite => {
                let p = u(self, x);
                hooks::lk_write(self, c, p).emit(self);
            }
            Rt::LkKeepMade => {
                let p = u(self, x);
                hooks::lk_keep_made(self, c, p).emit(self);
            }
            Rt::FreeAfterReads => {
                let (p, glue) = (u(self, x), u(self, y));
                hooks::free_after_reads(self, c, p, glue).emit(self);
            }
            Rt::LkShareMade => {
                let (p, o, glue) = (u(self, x), u(self, y), u(self, z));
                hooks::lk_share_made(self, c, p, o, glue).emit(self);
            }
            Rt::LkLeave => {
                let (p, o, glue) = (u(self, x), u(self, y), u(self, z));
                let keeps = w.unwrap_or_else(|| ice("lkLeave without keeps"));
                hooks::lk_leave(self, c, p, o, glue, ty::U8::arg(keeps)).emit(self);
            }
            _ => {
                let enter = w.unwrap_or_else(|| ice("xferKeepShared without its argument"));
                hooks::xfer_keep_shared(self, c, ty::U8::arg(enter)).emit(self);
            }
        }
    }
}

/// A call with a result, written to `dest`, or dropped without one.
fn put<R>(lw: &mut FnLower<'_, '_>, call: Call<R>, dest: Option<Place>) {
    match dest {
        Some(d) => call.emit_to(lw, d),
        None => {
            call.emit(lw);
        }
    }
}
