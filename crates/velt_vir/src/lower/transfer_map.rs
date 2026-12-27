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

use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, Cx, DropEntry, FnLower, Work};
use crate::tls::TlsCall;
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Rvalue, Terminator, Ty};

/// What `xferFind` returns outside a transfer.
pub(in crate::lower) const NO_TRANSFER: i128 = 1;

/// Set in std's `DEPTH` while a copy that stays on this thread is under way (transfer.velt `HERE`).
const STAYS: i128 = 0x8000_0000;

// What `xferSpawned` is told (std's `GIVEN`).
const ENDED: i128 = 0;
const SPAWNED: i128 = 1;
const WHOLE: i128 = 2;
const HANDED: i128 = 3;
const CAPTURED: i128 = 4;
/// What an argument of a spawned call is, at a place whose type says that there is a function: a copy
/// by design. As [`HANDED`], a closure in it that its maker still holds would be reported there too.
const ARGUMENT: i128 = SPAWNED;

impl Cx<'_> {
    /// `glue`, one that clones or transfers what an `any` holds, in the `any` table of `ty`: a value
    /// with functions in it is reached there by a type that doesn't tell of them, so they are
    /// reported also in what the program gives its own `spawn` ([`FnLower::xfer_given`]).
    pub(in crate::lower) fn untold_glue(&mut self, glue: Glue, ty: TyId) -> Glue {
        let to = match glue {
            Glue::DynClone => Glue::UntoldClone,
            Glue::DynTransfer => Glue::UntoldTransfer,
            _ => return glue,
        };
        let told = self.hir.closure_changes().is_empty()
            || !(self.hir.hooks_demanded()).contains(hook_index::xfer_begin)
            || !self.reaches_fn(ty);
        if told {
            glue
        } else {
            to
        }
    }
}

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

    /// Is a value of type `ty` that the program gives its own `spawn` a copy by design? The task
    /// works on a copy of it, as documented, and so do the plain functions in it: a change one
    /// makes is the copy's. So is what an arrow in a class field changes of its own object. Of
    /// what lies in an `any` or `unknown` in it, which doesn't say that there is a function, only
    /// the latter (`Cx::untold_glue`).
    fn given(&mut self, ty: TyId) -> bool {
        self.cx.reaches_fn(ty)
    }

    /// Says what is transferred next: a copy by design ([`SPAWNED`], [`WHOLE`]), or no more
    /// ([`ENDED`]). Std's own code gives nothing by design.
    fn xfer_spawned(&mut self, on: i128) {
        if !self.in_std() {
            self.xfer_say(on);
        }
    }

    /// `xferSpawned(on)`: nothing in a program without a closure to report.
    fn xfer_say(&mut self, on: i128) {
        if !self.has_xfer() || self.cx.hir.closure_changes().is_empty() {
            return;
        }
        let on = ty::U8::arg(cint(on, Ty::U8));
        _ = hooks::xfer_spawned(self, Construct::Transfer, on).emit(self);
    }

    /// Tells the transfer that began that this function doesn't use the variables `done` again, which live
    /// in cells: its share of one isn't one that counts, where a closure that changes the variable goes to
    /// a task.
    pub(in crate::lower) fn xfer_done(&mut self, done: &[velt_sema::hir::LocalId]) {
        let mut hides = false;
        for id in done {
            let info = &self.info[id.0 as usize];
            let (Some(l), ty) = (info.vir, info.ty) else {
                continue;
            };
            let holds = match self.cx.root_holds_counted(ty) {
                true if self.given(ty) => 2,
                true => 1,
                false => 0,
            };
            hides |= holds != 0;
            let trace = match self.cx.refers(ty) {
                true => super::cfunc(self.cx.func(Work::Glue(Glue::WeakBoxTrace, ty))),
                false => cint(0, Ty::Ptr),
            };
            self.xfer_done_with(l, holds, trace);
        }
        if !hides {
            return;
        }
        // The variables that are in use still, whatever is in the others.
        let held = |d: &DropEntry| match d {
            DropEntry::Local(l) if self.info[l.0 as usize].cell && !done.contains(l) => {
                self.info[l.0 as usize].vir
            }
            _ => None,
        };
        let drops = self.scopes.iter().flat_map(|s| &s.drops);
        for l in drops.filter_map(held).collect::<Vec<_>>() {
            self.xfer_done_with(l, 4, cint(0, Ty::Ptr));
        }
    }

    fn xfer_done_with(&mut self, l: Local, holds: i128, trace: Operand) {
        let cell = ty::USize::arg(self.as_usize(Operand::Copy(Place::local(l))));
        let holds = ty::USize::arg(cint(holds, Ty::U64));
        let trace = ty::USize::arg(self.as_usize(trace));
        _ = hooks::xfer_done(self, Construct::Transfer, cell, holds, trace).emit(self);
    }

    /// `f`, inside a transfer, transfers a value of type `ty` that the program gives its own `spawn`
    /// ([`Self::given`]).
    pub(in crate::lower) fn xfer_given(&mut self, ty: TyId, f: impl FnOnce(&mut Self)) {
        let ty = self.sub(ty);
        let given = self.given(ty);
        if given {
            self.xfer_spawned(ARGUMENT);
        }
        f(self);
        if given {
            self.xfer_spawned(ENDED);
        }
    }

    /// Of what is transferred from here on (`on`) no closure is reported, or from here on they are
    /// again.
    pub(in crate::lower) fn xfer_quiet(&mut self, on: bool) {
        self.xfer_spawned(if on { WHOLE } else { ENDED });
    }

    /// `f`, inside a transfer, transfers the function value of type `ty` a spawned call runs: a closure
    /// it captured that its maker still holds is reported, whatever the call is given (#7455).
    pub(in crate::lower) fn xfer_captured(&mut self, ty: TyId, f: impl FnOnce(&mut Self)) {
        let ty = self.sub(ty);
        let tells = self.given(ty);
        if tells {
            self.xfer_spawned(CAPTURED);
        }
        f(self);
        if tells {
            self.xfer_spawned(ENDED);
        }
    }

    /// Says that the value of type `ty` of the transfer that began is handed to a task as what it is,
    /// by its type (`Glue::TransferRoot`), not thrown or rejected with as an `any`: an arrow in it that
    /// changes its own object isn't reported, as the two hold each other and look held
    /// (closure_left.rs). Whether it was said: only in a program with such an arrow, as each spawn
    /// pays for it.
    pub(in crate::lower) fn xfer_handed(&mut self, ty: TyId) -> bool {
        let hands = self.has_xfer() && self.cx.hir.own_object_changes() && self.given(ty);
        if hands {
            self.xfer_say(HANDED);
        }
        hands
    }

    /// [`Self::xfer_end`], of a transfer of which [`Self::xfer_handed`] said something (`handed`).
    pub(in crate::lower) fn xfer_end_handed(&mut self, handed: bool) {
        match handed {
            true => _ = hooks::xfer_end_handed(self, Construct::Transfer).emit(self),
            false => self.xfer_end(),
        }
    }

    /// [`Self::transfer_value`] of a value the program gives its own `spawn`.
    pub(in crate::lower) fn transfer_spawned(&mut self, v: Operand, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        if !self.dead() && self.given(ty) && self.cx.root_transfers(ty) {
            self.xfer_spawned(ARGUMENT);
        }
        self.transfer_value(v, ty)
    }

    /// [`Self::transfer_value`] of a value a spawned async literal captured ([`Self::xfer_captured`]).
    pub(in crate::lower) fn transfer_captured(&mut self, v: Operand, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        if !self.dead() && self.given(ty) && self.cx.root_transfers(ty) {
            self.xfer_spawned(CAPTURED);
        }
        self.transfer_value(v, ty)
    }

    /// [`Self::transfer_value`] of a value the program hands over as a copy by design: also one it
    /// puts in `shared(...)`, with all there is in it. The end of the transfer ends that too.
    pub(in crate::lower) fn transfer_as_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        if !self.dead() && self.cx.root_transfers(ty) {
            self.xfer_spawned(WHOLE);
        }
        self.transfer_value(v, ty)
    }

    /// `Glue::UntoldClone` and `Glue::UntoldTransfer`: `glue` of the data pointer `data` of an `any`
    /// that holds a `ty`, in which nothing is a copy by design because a `spawn` was given it.
    pub(in crate::lower) fn untold_body(&mut self, glue: Glue, data: Local, ty: TyId) {
        let data = Operand::Copy(Place::local(data));
        let out = self.untold(|lw| {
            let out = lw.call_glue(glue, ty, vec![data]);
            lw.rvalue_temp(Ty::Ptr, Rvalue::Use(out))
        });
        self.terminate(Terminator::Return(out));
    }

    /// `f`, which hands over a promise of `slot`: what it settled with is no copy by design either,
    /// as one that settles later isn't, which its task hands over when it finishes.
    pub(in crate::lower) fn xfer_untold_in(&mut self, slot: TyId, f: impl FnOnce(&mut Self)) {
        let reports = self.has_xfer() && !self.cx.hir.closure_changes().is_empty();
        match reports && self.cx.reaches_fn(slot) {
            true => self.untold(f),
            false => f(self),
        }
    }

    /// `f`, in which nothing is a copy by design because a `spawn` was given it.
    fn untold<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = hooks::xfer_untold(self, Construct::Transfer).emit(self);
        let was = self.rvalue_temp(Ty::U8, Rvalue::Use(was.op()));
        let out = f(self);
        let on = Rvalue::Binary(BinOp::Ne, was, cint(0, Ty::U8));
        let on = self.rvalue_temp(Ty::Bool, on);
        let done = self.new_block();
        self.when(on, done);
        self.xfer_spawned(SPAWNED);
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// The closure whose environment is at `env` is transferred, described by `d`
    /// (glue/closure_left.rs).
    pub(in crate::lower) fn xfer_watch(&mut self, env: Operand, d: Operand) {
        let (env, d) = (
            ty::USize::arg(self.as_usize(env)),
            ty::USize::arg(self.as_usize(d)),
        );
        _ = hooks::xfer_watch(self, Construct::Transfer, env, d).emit(self);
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
