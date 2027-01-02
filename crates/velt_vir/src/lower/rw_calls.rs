//! The calls of a `Mutex`'s and an `RwLock`'s locks and read mode (#2196 C3, C4, #4079): std's
//! hooks on every target (std/lang/hooks/mutex.velt, mutex_slow.velt, rw_read.velt,
//! rw_write.velt, read_mode.velt), which sema demanded for a program that locks a `Mutex`
//! (`Construct::Mutex`) or makes an `RwLock` (`Construct::RwLock`). No runtime has a copy: on
//! WebAssembly's one thread std's slow paths end in a deadlock's panic (`#word-wait`). Each call
//! site names the call it lowers ([`LockCall`]), and this picks the hook: their arguments are the
//! old runtime functions', an address passed as a `usize`.

mod as_caller;
mod stored_as;
mod whose;
pub(super) use as_caller::AsCaller;
pub(super) use whose::Whose;

use crate::lower::hook_calls::{self as hooks, ty, Call, Construct, HookTy};
use crate::lower::{cint, ice, FnLower};
use crate::vir::{Operand, Place, Rvalue, Ty};
use velt_common::std_hooks::hook_index;

/// A lock or read-mode call lowering makes, by the hook it becomes (read_mode.velt names each
/// after the runtime function it replaced).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LockCall {
    /// `mutexLock`: a `with`'s lock outside read mode.
    MutexLock,
    /// `mutexLockChecked`: a `with`'s lock in code that may run in a `read` callback.
    MutexLockChecked,
    /// `mutexUnlock`.
    MutexUnlock,
    /// `rwRead` / `rwReadUnlock`: a shared `read`.
    RwLockRead,
    RwLockReadUnlock,
    /// `rwWrite` / `rwWriteUnlock`: a `write`.
    RwLockWrite,
    RwLockWriteUnlock,
    /// `rwReadAlone` / `rwReadAloneUnlock`: a `read` of a value readers can't share.
    RwLockReadAlone,
    RwLockReadAloneUnlock,
    /// `rwReadInTurn` / `rwReadInTurnUnlock`: a shared `read` in a program whose readers take turns
    /// (whose.rs).
    RwLockReadInTurn,
    RwLockReadInTurnUnlock,
    /// Read mode's calls (read_mode.velt).
    LkMode,
    LkWrite,
    LkLeave,
    LkLeaveTo,
    LkAsCaller,
    LkKeepMade,
    LkShareMade,
    LkKeptAgain,
    LkKeptBefore,
    FreeAfterReads,
    XferKeepShared,
}

impl FnLower<'_, '_> {
    /// The call `r` with `args`, its result to `dest`.
    pub(super) fn rw_call(&mut self, r: LockCall, args: Vec<Operand>, dest: Option<Place>) {
        if matches!(
            r,
            LockCall::MutexLock | LockCall::MutexLockChecked | LockCall::MutexUnlock
        ) {
            return self.mutex_call(r, args);
        }
        if !self.cx.demands(hook_index::lk_mode) {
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
            LockCall::RwLockRead => {
                let (p, how) = (word(self), word(self));
                let call = hooks::rw_read(self, c, p, how);
                put(self, call, dest);
            }
            LockCall::RwLockWrite => {
                let (p, reader) = (word(self), word(self));
                let call = hooks::rw_write(self, c, p, reader);
                put(self, call, dest);
            }
            LockCall::RwLockReadAlone => {
                let (p, reader) = (word(self), word(self));
                let call = hooks::rw_read_alone(self, c, p, reader);
                put(self, call, dest);
            }
            LockCall::RwLockReadAloneUnlock => {
                let (p, how) = (word(self), word(self));
                hooks::rw_read_alone_unlock(self, c, p, how).emit(self);
            }
            LockCall::RwLockReadInTurn => {
                let (p, reader) = (word(self), word(self));
                let call = hooks::rw_read_in_turn(self, c, p, reader);
                put(self, call, dest);
            }
            LockCall::RwLockReadInTurnUnlock => {
                let (p, how) = (word(self), word(self));
                hooks::rw_read_in_turn_unlock(self, c, p, how).emit(self);
            }
            LockCall::RwLockReadUnlock => {
                let (p, how) = (word(self), word(self));
                hooks::rw_read_unlock(self, c, p, how).emit(self);
            }
            LockCall::RwLockWriteUnlock => {
                let (p, reader) = (word(self), word(self));
                hooks::rw_write_unlock(self, c, p, reader).emit(self);
            }
            LockCall::LkKeptAgain => {
                let o = word(self);
                let call = hooks::lk_kept_again(self, c, o);
                put(self, call, dest);
            }
            LockCall::LkKeptBefore => {
                let o = word(self);
                let call = hooks::lk_kept_before(self, c, o);
                put(self, call, dest);
            }
            LockCall::LkLeaveTo => {
                let levels = a
                    .next()
                    .unwrap_or_else(|| ice("lkLeaveTo without its levels"));
                let call = hooks::lk_leave_to(self, c, ty::U64::arg(levels));
                put(self, call, dest);
            }
            LockCall::LkAsCaller => {
                let to = a
                    .next()
                    .unwrap_or_else(|| ice("lkAsCaller without its depth"));
                let call = hooks::lk_as_caller(self, c, ty::U64::arg(to));
                put(self, call, dest);
            }
            LockCall::LkMode => {
                let call = match self.cx.boxing.as_caller.get() {
                    true => hooks::lk_caller_mode(self, c),
                    false => hooks::lk_mode(self, c),
                };
                put(self, call, dest);
            }
            _ => self.rw_call_void(r, a.collect()),
        }
    }

    /// A `Mutex`'s lock or unlock `r` of the lock word at `args[0]`: std's compare-and-swap
    /// (mutex.velt), whose slow paths wait for a held lock or wake a waiting thread, or the
    /// checked lock (mutex_slow.velt), which refuses it in read mode first. Sema demands them for
    /// every program that locks a `Mutex`: one it did not (a hand-built program) is an internal
    /// error, as no runtime has a lock.
    fn mutex_call(&mut self, r: LockCall, args: Vec<Operand>) {
        if !self
            .cx
            .hir
            .hooks_demanded()
            .contains(hook_index::mutex_lock)
        {
            ice("a Mutex lock in a program sema demanded no Mutex hooks for");
        }
        let [lock] = <[Operand; 1]>::try_from(args)
            .unwrap_or_else(|_| ice("a Mutex's lock and unlock take its lock word alone"));
        let p = ty::USize::arg(self.as_usize(lock));
        let c = Construct::Mutex;
        match r {
            LockCall::MutexLock => hooks::mutex_lock(self, c, p).emit(self),
            LockCall::MutexLockChecked => hooks::mutex_lock_checked(self, c, p).emit(self),
            _ => hooks::mutex_unlock(self, c, p).emit(self),
        };
    }

    /// The call `r` in a program sema demanded no `RwLock` hooks for: one that makes no `RwLock`
    /// and reads none, so no thread is ever in read mode. Read mode's calls are what they do
    /// outside it: nothing, `lkMode` and the kept answers 0, `lkLeaveTo` the levels it is given
    /// (what its caller puts back). A read or write there is an internal error: only an `RwLock`
    /// reaches one, and no runtime has one.
    fn rw_without_lock(&mut self, r: LockCall, args: Vec<Operand>, dest: Option<Place>) {
        let value = match r {
            LockCall::RwLockRead
            | LockCall::RwLockWrite
            | LockCall::RwLockReadUnlock
            | LockCall::RwLockWriteUnlock
            | LockCall::RwLockReadAlone
            | LockCall::RwLockReadAloneUnlock
            | LockCall::RwLockReadInTurn
            | LockCall::RwLockReadInTurnUnlock => {
                ice("an RwLock read or write in a program sema demanded no RwLock hooks for")
            }
            LockCall::LkMode | LockCall::LkKeptAgain | LockCall::LkKeptBefore => cint(0, Ty::U8),
            LockCall::LkLeaveTo | LockCall::LkAsCaller => {
                (args.into_iter().next()).unwrap_or_else(|| ice("lkLeaveTo without its levels"))
            }
            _ => return,
        };
        if let Some(d) = dest {
            self.assign(d, Rvalue::Use(value));
        }
    }

    /// The read-mode calls without a result.
    fn rw_call_void(&mut self, r: LockCall, args: Vec<Operand>) {
        let c = Construct::RwLock;
        let mut a = args.into_iter();
        let mut next = || {
            a.next()
                .unwrap_or_else(|| ice("a read-mode call without its arguments"))
        };
        let (x, y, z, w) = match r {
            LockCall::LkWrite | LockCall::LkKeepMade => (Some(next()), None, None, None),
            LockCall::FreeAfterReads => (Some(next()), Some(next()), None, None),
            LockCall::LkShareMade => (Some(next()), Some(next()), Some(next()), None),
            LockCall::LkLeave => (Some(next()), Some(next()), Some(next()), Some(next())),
            LockCall::XferKeepShared => (None, None, None, Some(next())),
            _ => ice("rw_call of a call that is no RwLock or read-mode call"),
        };
        let u = |lw: &mut Self, op: Option<Operand>| {
            let op = op.unwrap_or_else(|| ice("a read-mode call without its arguments"));
            ty::USize::arg(lw.as_usize(op))
        };
        match r {
            LockCall::LkWrite => {
                let p = u(self, x);
                hooks::lk_write(self, c, p).emit(self);
            }
            LockCall::LkKeepMade => {
                let p = u(self, x);
                hooks::lk_keep_made(self, c, p).emit(self);
            }
            LockCall::FreeAfterReads => {
                let (p, glue) = (u(self, x), u(self, y));
                hooks::free_after_reads(self, c, p, glue).emit(self);
            }
            LockCall::LkShareMade => {
                let (p, o, glue) = (u(self, x), u(self, y), u(self, z));
                hooks::lk_share_made(self, c, p, o, glue).emit(self);
            }
            LockCall::LkLeave => {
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
