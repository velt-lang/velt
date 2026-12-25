//! The calls of the transfer map (std/lang/hooks/transfer.velt, #3584; rt_abi_async.md
//! "Transfers"): the copies made during one transfer of a value to another thread, so an object
//! reached twice is copied once and a cycle is copied as a cycle. The transfer and clone glue
//! (glue/transfer*.rs, glue/clone.rs, glue/many.rs, transfer.rs, caller_stores.rs,
//! leave_levels.rs) call std's hooks through these.
//!
//! Sema demands the hooks where live code has a construct that can start a transfer
//! (`Construct::Transfer`, velt_sema `lazy_std/live_walk.rs`); `transfer_sites` in velt_vir's
//! tests lists every place lowering starts one with the construct that covers it. Where the
//! hooks were not demanded, no transfer can start: each call is then its answer outside a
//! transfer, as in a program built without std (velt_vir's own tests on hand-built HIR), and a
//! begin is left out. Such a begin is in glue no transfer reaches: a closure's environment
//! carries its transfer entry whether or not anything transfers it, and with std loaded up
//! front (`VELT_EAGER_STD`) the map's module is in the program though nothing demanded it.

use velt_common::std_hooks::hook_index;
use velt_sema::hir::TyId;

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, FnLower};
use crate::tls::TlsCall;
use crate::vir::{BinOp, BlockId, Operand, Place, Rvalue, Ty};

/// What `xferFind` returns outside a transfer.
pub(in crate::lower) const NO_TRANSFER: i128 = 1;

/// Set in std's `DEPTH` while a copy that stays on this thread is under way (transfer.velt `HERE`).
const STAYS: i128 = 0x8000_0000;

impl FnLower<'_, '_> {
    /// Can a transfer be open where this call runs? Not in a program built without std, nor in
    /// one whose live code starts none (sema demanded no transfer hook): then each call is its
    /// answer outside a transfer, and a begin is left out (module docs). A demanded hook its
    /// loaded module lacks is an internal error (`std_hook_if_loaded`), not transfers left out.
    pub(in crate::lower) fn has_xfer(&mut self) -> bool {
        let begin = velt_common::std_hook!(xfer_begin);
        (self.cx.hir.hooks_demanded()).contains(hook_index::xfer_begin)
            && self.cx.std_hook_if_loaded(begin).is_some()
    }

    /// The start of a transfer (nested ones nest).
    pub(in crate::lower) fn xfer_begin(&mut self) {
        if self.has_xfer() {
            _ = hooks::xfer_begin(self, Construct::Transfer).emit(self);
        }
    }

    /// The start of a transfer of one function value, whose environment is `env`.
    pub(in crate::lower) fn xfer_begin_fn(&mut self, env: Operand) {
        if self.has_xfer() {
            let env = ty::USize::arg(self.as_usize(env));
            _ = hooks::xfer_begin_fn(self, Construct::Transfer, env).emit(self);
        }
    }

    /// Is `env` the environment of the one function value the transfer under way is of?
    pub(in crate::lower) fn xfer_is_fn(&mut self, env: Operand) -> Operand {
        if !self.has_xfer() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let get = TlsCall::Get {
            id: crate::tls::stable_id(crate::tls::XFER_FN_SLOT),
            bits: 64,
            init: 0,
        };
        let of = self.tls_call(get, vec![]);
        let env = self.as_usize(env);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, of, env))
    }

    /// The start of a copy that uses the map and stays on this thread (an explicit `clone()`,
    /// the captures an async closure copies for a call): a function in it shares its variables
    /// with the one it is copied from, as outside a transfer. `fns`: may it hold one? Inside a
    /// transfer to another task it is part of that.
    pub(in crate::lower) fn xfer_begin_here(&mut self, fns: bool) {
        if !fns {
            return self.xfer_begin();
        }
        if self.has_xfer() {
            _ = hooks::xfer_here_begin(self, Construct::Transfer).emit(self);
        }
    }

    /// `f`, in a transfer to another task only: not outside one, nor in a copy that stays here
    /// ([`Self::xfer_begin_here`]).
    pub(in crate::lower) fn when_leaving(&mut self, f: impl FnOnce(&mut Self)) {
        if !self.has_xfer() {
            return;
        }
        // 0 less 1 wraps round: above the depths without the bit.
        let depth = self.xfer_depth();
        let below = Rvalue::Binary(BinOp::Sub, depth, cint(1, Ty::U32));
        let below = self.rvalue_temp(Ty::U32, below);
        let leaves = Rvalue::Binary(BinOp::Lt, below, cint(STAYS - 1, Ty::U32));
        let leaves = self.rvalue_temp(Ty::Bool, leaves);
        let next = self.new_block();
        self.when(leaves, next);
        f(self);
        self.goto(next);
        self.switch_to(next);
    }

    /// The start of a transfer keeping what a `read` callback's caller holds (caller_stores.rs).
    pub(in crate::lower) fn xfer_keep_begin(&mut self) {
        if self.has_xfer() {
            _ = hooks::xfer_keep_begin(self, Construct::Transfer).emit(self);
        }
    }

    /// The start of a transfer keeping what a `read` callback made (leave_levels.rs).
    pub(in crate::lower) fn xfer_share_begin(&mut self) {
        if self.has_xfer() {
            _ = hooks::xfer_share_begin(self, Construct::Transfer).emit(self);
        }
    }

    /// `f` transfers a value of type `ty` that the program hands to a task as what it is: given to
    /// `spawn`, or by its type (`Glue::TransferRoot`), not thrown or rejected with as an `any`. The
    /// task works on a copy of it: what an arrow in it changes of its own object is the copy's
    /// (glue/closure_left.rs).
    pub(in crate::lower) fn xfer_given(&mut self, ty: TyId, f: impl FnOnce(&mut Self)) {
        let ty = self.sub(ty);
        if !self.has_xfer() || !self.cx.reaches_fn(ty) {
            return f(self);
        }
        let on = |v| ty::U8::arg(cint(v, Ty::U8));
        _ = hooks::xfer_spawned(self, Construct::Transfer, on(1)).emit(self);
        f(self);
        _ = hooks::xfer_spawned(self, Construct::Transfer, on(0)).emit(self);
    }

    /// Is such a value transferred now ([`Self::xfer_given`])? Asked in a program that can start a
    /// transfer.
    pub(in crate::lower) fn xfer_is_given(&mut self) -> Operand {
        let v = hooks::xfer_is_spawned(self, Construct::Transfer)
            .emit(self)
            .op();
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, v, cint(0, Ty::U8)))
    }

    /// The end of a transfer: the outermost forgets the copies and releases what it deferred.
    pub(in crate::lower) fn xfer_end(&mut self) {
        if self.has_xfer() {
            _ = hooks::xfer_end(self, Construct::Transfer).emit(self);
        }
    }

    /// Into `dest` (a `u8`): 1 in a transfer that keeps what the caller holds, 2 in one that
    /// keeps what the reader made, else 0.
    pub(in crate::lower) fn xfer_keeps(&mut self, dest: Place) {
        let v = match self.has_xfer() {
            true => hooks::xfer_keeps(self, Construct::Transfer).emit(self).op(),
            false => cint(0, Ty::U8),
        };
        self.assign(dest, Rvalue::Use(v));
    }

    /// Std's `DEPTH` on this thread, read in line.
    fn xfer_depth(&mut self) -> Operand {
        let id = crate::tls::stable_id(crate::tls::XFER_DEPTH_SLOT);
        let depth = TlsCall::Get {
            id,
            bits: 32,
            init: 0,
        };
        self.tls_call(depth, vec![])
    }

    /// In a program that installs values on workers, goes on only where a transfer is under way on
    /// this thread, else to `none`: std's `DEPTH`, read in line. The types of its module variables
    /// are copied across threads there (module_copy.rs), so every clone of one asks, also where
    /// nothing else in the program hands such an object to a thread. Elsewhere `xfer_find` asks.
    pub(in crate::lower) fn xfer_open(&mut self, none: BlockId) {
        if !self.cx.std_used("isolates") || !self.has_xfer() {
            return;
        }
        let depth = self.xfer_depth();
        let open = Rvalue::Binary(BinOp::Ne, depth, cint(0, Ty::U32));
        let open = self.rvalue_temp(Ty::Bool, open);
        self.when(open, none);
    }

    /// Into `dest` (a pointer): the copy made of the counted object `obj` in this transfer, null
    /// if none yet, [`NO_TRANSFER`] outside a transfer.
    pub(in crate::lower) fn xfer_find(&mut self, obj: Operand, dest: Place) {
        let v = match self.has_xfer() {
            true => {
                let obj = ty::USize::arg(self.as_usize(obj));
                let found = hooks::xfer_find(self, Construct::Transfer, obj)
                    .emit(self)
                    .op();
                self.cast_to(found, Ty::U64, Ty::Ptr)
            }
            false => cint(NO_TRANSFER, Ty::Ptr),
        };
        self.assign(dest, Rvalue::Use(v));
    }

    /// `copy` is the copy made of `obj` in this transfer.
    pub(in crate::lower) fn xfer_record(&mut self, obj: Operand, copy: Operand) {
        if !self.has_xfer() {
            return;
        }
        let (obj, copy) = (self.as_usize(obj), self.as_usize(copy));
        _ = hooks::xfer_record(
            self,
            Construct::Transfer,
            ty::USize::arg(obj),
            ty::USize::arg(copy),
        )
        .emit(self);
    }

    /// Hands the reference to `obj` to the transfer, released with its drop glue `drop` (a
    /// function's address) when the transfer ends: true if so; outside a transfer false, and
    /// the caller releases it.
    pub(in crate::lower) fn xfer_defer(&mut self, obj: Operand, drop: Operand) -> Operand {
        if !self.has_xfer() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let (obj, drop) = (self.as_usize(obj), self.as_usize(drop));
        let took = hooks::xfer_defer(
            self,
            Construct::Transfer,
            ty::USize::arg(obj),
            ty::USize::arg(drop),
        );
        let took = took.emit(self).op();
        let zero = cint(0, Ty::U8);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, took, zero))
    }

    /// The word `slot` of std's on this thread becomes `set`, in line.
    fn xfer_word(&mut self, slot: &str, bits: u32, set: Operand) {
        let id = crate::tls::stable_id(slot);
        let call = TlsCall::Set { id, bits, init: 0 };
        self.tls_call(call, vec![set]);
    }

    /// Between the transfer under way and the call of the function with environment `env` it made
    /// for a task (`park`), or in that call: the transfer is parked, or goes on.
    pub(in crate::lower) fn park_transfer(&mut self, env: Operand, park: bool) {
        let (parked, depth) = match park {
            true => (self.as_usize(env), 0),
            false => (cint(0, Ty::U64), 1),
        };
        self.xfer_word(crate::tls::XFER_PARKED_SLOT, 64, parked);
        self.xfer_word(crate::tls::XFER_DEPTH_SLOT, 32, cint(depth, Ty::U32));
    }

    /// Is a transfer parked for the call of the function with environment `env`?
    pub(in crate::lower) fn xfer_parked_for(&mut self, env: Operand) -> Operand {
        let get = TlsCall::Get {
            id: crate::tls::stable_id(crate::tls::XFER_PARKED_SLOT),
            bits: 64,
            init: 0,
        };
        let of = self.tls_call(get, vec![]);
        let env = self.as_usize(env);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, of, env))
    }

    /// The end of the transfer parked for the call of the function with environment `env`.
    pub(in crate::lower) fn end_parked(&mut self, env: Operand) {
        let still = self.xfer_parked_for(env.clone());
        let (here, aside, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(still, here, aside);
        self.switch_to(here);
        self.xfer_word(crate::tls::XFER_PARKED_SLOT, 64, cint(0, Ty::U64));
        self.xfer_end();
        self.goto(done);
        self.switch_to(aside);
        let env = ty::USize::arg(self.as_usize(env));
        _ = hooks::xfer_unpark(self, Construct::Transfer, env).emit(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// Into `dest` (a `u32`): the transfer under way set aside while user code runs, its depth
    /// (0: none).
    pub(in crate::lower) fn xfer_suspend(&mut self, dest: Place) {
        let v = match self.has_xfer() {
            true => hooks::xfer_suspend(self, Construct::Transfer)
                .emit(self)
                .op(),
            false => cint(0, Ty::U32),
        };
        self.assign(dest, Rvalue::Use(v));
    }

    /// The transfer `xfer_suspend` set aside (its result `depth`), continued.
    pub(in crate::lower) fn xfer_resume(&mut self, depth: Operand) {
        if self.has_xfer() {
            _ = hooks::xfer_resume(self, Construct::Transfer, ty::U32::arg(depth)).emit(self);
        }
    }
}
