//! Transfer glue bodies (lower/transfer.rs): make a value that is about to enter another
//! thread safe there, in place. A counted object the sender holds the only reference to (a
//! count of 1) stays, and its parts are transferred in turn; one that is still shared is replaced by a
//! deep copy (made by the clone glue, so a resource is copied by its own `clone()`, whose result
//! is transferred in turn: `settle_copy`, transfer_settle.rs) and the sender's reference released. Values that cannot reach a counted object are left alone.
//!
//! Class objects in a hierarchy with a vtable and interface values transfer through their
//! vtable (`SLOT_TRANSFER`), closures through their environment's transfer entry
//! (`build_env_transfer`, transfer_env.rs), and a promise asks the executor to transfer its result
//! on the task that produces it (`schedTransfer`, #160).

use velt_sema::hir::{DefId, TyId, TyKind};

use super::{Glue, SLOT_TRANSFER};
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::rw_calls::LockCall;
use crate::lower::{cfunc, cint, unit, FnLower, Work};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

pub(super) use crate::lower::transfer_map::NO_TRANSFER;

impl<'c, 'h> FnLower<'c, 'h> {
    /// A whole value's transfer (a `spawn` argument, a channel message, a task's result): one
    /// transfer for std's transfer map, so an object reached twice is copied once and a
    /// cycle is copied as a cycle.
    pub(super) fn transfer_root_body(&mut self, p: vir::Local, ty: TyId) {
        self.cx.note_transfer(ty);
        let place = self.deref_param(p, ty);
        self.xfer_begin_root(&place, ty);
        // A value that holds an `any` may be a thrown one.
        let handed = !self.cx.holds_any(ty) && self.xfer_handed(ty);
        self.transfer_in_place(place, ty);
        self.xfer_end_handed(handed);
        self.terminate(Terminator::Return(unit()));
    }

    pub(super) fn transfer_body(&mut self, p: vir::Local, ty: TyId) {
        let place = self.deref_param(p, ty);
        let proxy = self.cx.proxiable(ty).then(|| {
            let done = self.new_block();
            let at = place.clone();
            self.proxy_glue_split(&place, done, |lw, up, pty| lw.transfer_proxy(&at, up, pty));
            done
        });
        self.transfer_expand(&place, ty);
        if let Some(done) = proxy {
            self.goto(done);
            self.switch_to(done);
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// A typed proxy at `at` (its `Proxy` object, untagged, at `up`): the object transferred
    /// as an `any` holding it is (a deep copy of it, its target and its handler when shared),
    /// and stored back tagged.
    fn transfer_proxy(&mut self, at: &Place, up: Place, pty: TyId) {
        self.transfer_in_place(up.clone(), pty);
        let t = self.proxy_tag(Operand::Copy(up));
        self.assign(at.clone(), Rvalue::Use(t));
    }

    fn transfer_expand(&mut self, place: &Place, ty: TyId) {
        if let Some(name) = self.cx.weak_class(ty) {
            // Its slot in the runtime's weak table belongs to the thread that made it, so
            // neither a move nor a copy is safe. Sema rejects the visible cases (velt_sema
            // weak_threads.rs); this is one in a function value's environment, or behind a type
            // sema could not see into (docs/internals/design/weak-refs.md).
            self.panic_msg(&format!(
                "a `{name}` cannot go to another thread (`spawn`, a channel, `shared(...)` or a `Mutex`'s value), also inside a function value that captured it: it belongs to the task that made it; make it on the task that uses it"
            ));
            return;
        }
        if self.cx.boxed(ty) {
            return self.transfer_boxed(place, ty);
        }
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) if self.cx.is_class(ty) => self.transfer_object(place, ty, d),
            TyKind::Adt(..) if self.is_enum(ty) => self.transfer_variants(place, ty),
            TyKind::Result(..) => self.transfer_variants(place, ty),
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                let tys = self.cx.part_types(ty);
                for (i, t) in tys.into_iter().enumerate() {
                    if !self.cx.is_unit(t) {
                        let fp = self.field_place(place, ty, i as u32);
                        self.transfer_in_place(fp, t);
                    }
                }
            }
            TyKind::Option(e, _) => self.transfer_option(place, ty, e),
            TyKind::Array(e) => self.transfer_elems(place, e),
            TyKind::Promise(..) => self.transfer_promise(place, ty),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => self.transfer_closure(place),
            TyKind::Dyn(..) => {
                self.note_dyn_glue(SLOT_TRANSFER, ty);
                let data = proj(place, Proj::Field(0));
                let vt = Operand::Copy(proj(place, Proj::Field(1)));
                if !self.cx.has_proxies() {
                    return self.via_vtable(&data, vt);
                }
                let at = data.clone();
                self.proxy_dyn_data(
                    &data,
                    |lw, up, pty| lw.transfer_proxy(&at, up, pty),
                    |lw| lw.via_vtable(&data, vt),
                );
            }
            _ => {}
        }
    }

    /// Replace the object or data pointer at `ptr` by the result of the `SLOT_TRANSFER` entry
    /// of vtable `vt` (null: nothing there).
    fn via_vtable(&mut self, ptr: &Place, vt: Operand) {
        let vt = self.rvalue_temp(Ty::Ptr, Rvalue::Use(vt));
        let done = self.new_block();
        let nn = self.non_null(vt.clone());
        self.when(nn, done);
        let f = self.dispatch(vt, SLOT_TRANSFER);
        let new = self.call_entry(f, vec![Operand::Copy(ptr.clone())], vec![Ty::Ptr], Ty::Ptr);
        self.assign(ptr.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(done);
    }

    fn transfer_object(&mut self, place: &Place, ty: TyId, d: DefId) {
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        self.extras_split((place, ty), done, |lw, src, tag, any| {
            lw.transfer_in_place(src.clone(), any);
            lw.extras_put_back(place, src, tag);
        });
        let nn = self.non_null(obj.clone());
        self.when(nn, done);
        if self.cx.has_header(d) {
            let vt = self.obj_vtable(obj, ty);
            self.note_class_glue(SLOT_TRANSFER, ty);
            self.via_vtable(place, vt);
        } else {
            let new = self.call_glue(Glue::ObjTransfer, ty, vec![obj]);
            self.assign(place.clone(), Rvalue::Use(new));
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// `(obj) -> obj'` of class `ty` (see module docs).
    pub(super) fn obj_transfer_body(&mut self, obj: vir::Local, ty: TyId) {
        if self.cx.is_generator_obj(ty) {
            // Its state may share objects with this thread, and cannot be walked or copied.
            // Sema rejects the visible cases; this is one behind an interface value.
            let msg =
                "a generator cannot go to another thread (`spawn`, a channel, or `shared(...)`)";
            self.check_if_tagged(obj, |lw, _| lw.walk_panic(msg));
            self.panic_msg(msg);
            return;
        }
        if let Some(name) = self.cx.weak_holder(ty) {
            // Its `weak` fields hold slots of this task's weak core, which neither a move nor a
            // copy may take to another thread. Sema rejects the visible cases (velt_sema
            // weak_threads.rs); this is one in a function value's environment, behind an
            // `unknown`, or in a subclass object behind its base class's type.
            let msg = format!(
                "a `{name}`, which has a `weak` field, cannot go to another thread (`spawn`, a channel, `shared(...)` or a `Mutex`'s value), also inside a function value that captured it: its `weak` fields belong to the task that made them"
            );
            self.check_if_tagged(obj, |lw, _| lw.walk_panic(&msg));
            self.panic_msg(&msg);
            return;
        }
        let reenters = self.cx.walk_reenters(ty);
        let tail = self.cx.walk_tail(ty);
        self.check_if_tagged(obj, |lw, o| {
            lw.walk_visit_entry(reenters, o.clone());
            match tail {
                Some(tail) if lw.walk_loops() => lw.many_check_chain(o, ty, tail),
                _ => {
                    let op = lw.operand_place(o, Ty::Ptr);
                    lw.panic_if_strict_object(&op, ty);
                    for (i, t) in lw.cx.part_types(ty).into_iter().enumerate() {
                        let fp = lw.field_place(&op, ty, i as u32);
                        lw.many_check(fp, t);
                    }
                }
            }
            lw.walk_leave(reenters);
        });
        let o = Operand::Copy(Place::local(obj));
        let out = self.temp(Ty::Ptr);
        self.assign(Place::local(out), Rvalue::Use(o.clone()));
        let done = self.new_block();
        // Set when the fields are kept under an object the reader still references.
        let entered = self.temp(Ty::U8);
        self.assign(Place::local(entered), Rvalue::Use(cint(0, Ty::U8)));
        // One that a constant holds to the end is every task's, and stays itself (rc_lasting.rs).
        self.leave_lasting(&o, ty, done);
        if self.cx.counted(ty) {
            let (unique, shared) = (self.new_block(), self.new_block());
            let one = self.unique_of(o.clone(), ty);
            self.branch(one, unique, shared);
            self.switch_to(shared);
            let keep = self.keep_callers(o.clone(), ty, [done, unique], entered);
            self.find_copy(o.clone(), ty, |lw, copy| {
                lw.take_found(o.clone(), copy, ty, Place::local(out));
                lw.goto(done);
            });
            // Settled inside `copy`, before the original's release is deferred: a settle that
            // panics leaves the original owned once, by its holder (see `shared_copy`).
            let new = self.shared_copy(o.clone(), ty, true, |lw, v| {
                let new = lw.call_glue(Glue::ObjClone, ty, vec![v]);
                let new = lw.settle_copy(new, ty);
                lw.settle_shared(new, ty, keep)
            });
            self.assign(Place::local(out), Rvalue::Use(new));
            self.goto(done);
            self.switch_to(unique);
            // Moved out of a `read` callback: no longer the reader's own (locks.rs).
            self.leave_read(o.clone(), ty);
            // Moved to another task: out of this task's tracked set (std's cycles.velt).
            if self.cx.tracked_class(ty) {
                self.untrack_sent(o.clone());
            }
            self.unless_kept_before(o.clone(), done, entered);
        }
        // A view leaves the table of views before its target may be copied (any_view.rs).
        let view_of = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => Some(d),
            _ => None,
        };
        if let Some(d) = view_of {
            self.proxy_unview(o.clone(), d);
        }
        // A record view arrives as a plain record of its mirror (record_view.rs).
        self.record_view_detach(&Place::local(obj), ty);
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            let fp = self.field_place(&Place::local(obj), ty, i as u32);
            self.transfer_in_place(fp, t);
        }
        // Its keys may now be copies at other addresses (glue/clone.rs).
        self.map_copy_rehash(o.clone(), ty);
        if let Some(d) = view_of {
            self.proxy_review(o, d);
        }
        self.goto(done);
        self.switch_to(done);
        self.leave_kept(entered);
        self.terminate(Terminator::Return(Operand::Copy(Place::local(out))));
    }

    /// `(data) -> data'` of an interface value whose implementor is `ty`: class objects and
    /// boxed values are their own data pointer; other data is a heap box only this interface
    /// value owns (share.rs copies it), transferred in place, or a shared box
    /// (any_borrowed.rs), first copied when other references share it.
    pub(super) fn dyn_transfer_body(&mut self, data: vir::Local, ty: TyId) {
        self.check_if_tagged(data, |lw, d| {
            let dp = Place::local(lw.copy_to_temp(d, Ty::Ptr));
            if lw.cx.is_class(ty) || lw.cx.boxed(ty) {
                lw.many_check(dp, ty);
            } else {
                let vt = lw.cx.ty(ty);
                lw.many_check(proj(&dp, Proj::Deref(vt)), ty);
            }
        });
        if self.cx.is_class(ty) || self.cx.boxed(ty) {
            self.transfer_in_place(Place::local(data), ty);
        } else {
            if self.cx.shared_dyn_box(ty) {
                self.unshare_dyn_box(data, ty);
            }
            let p = self.deref_param(data, ty);
            self.transfer_in_place(p, ty);
        }
        self.terminate(Terminator::Return(Operand::Copy(Place::local(data))));
    }

    /// A counted box at `place`: its contents transferred when it is unique, else a copy.
    fn transfer_boxed(&mut self, place: &Place, ty: TyId) {
        let payload = self.cx.payload_ty(ty);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        // Set when the parts are kept under an object the reader still references (std's
        // `xferKeepShared`, std/lang/hooks/read_mode.velt).
        let entered = self.temp(Ty::U8);
        self.assign(Place::local(entered), Rvalue::Use(cint(0, Ty::U8)));
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        self.keep_undefined_array(p.clone(), ty, done);
        self.leave_lasting(&p, ty, done);
        let (unique, shared) = (self.new_block(), self.new_block());
        let one = self.unique_of(p.clone(), ty);
        self.branch(one, unique, shared);
        self.switch_to(shared);
        let keep = self.keep_callers(p.clone(), ty, [done, unique], entered);
        self.find_copy(p.clone(), ty, |lw, copy| {
            lw.take_found(p.clone(), copy, ty, place.clone());
            lw.goto(done);
        });
        // Settled inside `copy`, before the original's release is deferred (see `shared_copy`).
        let new = self.shared_copy(p.clone(), ty, true, |lw, v| {
            let c = lw.clone_value(v, ty);
            let new = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(c));
            let new = lw.settle_copy(new, ty);
            lw.settle_shared(new, ty, keep)
        });
        self.assign(place.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(unique);
        // Moved out of a `read` callback: no longer the reader's own (locks.rs).
        self.leave_read(p.clone(), ty);
        // Moved to another task: out of this task's tracked set (std's cycles.velt).
        if self.cx.tracked_class(ty) {
            self.untrack_sent(p.clone());
        }
        self.unless_kept_before(p.clone(), done, entered);
        let pp = self.operand_place(p, Ty::Ptr);
        let value = proj(&pp, Proj::Deref(payload));
        match self.cx.kind(ty) {
            TyKind::Array(e) => self.transfer_elems(&value, e),
            _ => {
                // A tuple view goes as a plain tuple of its elements (tuple_view.rs).
                if self.cx.tuple_view(ty) {
                    self.tuple_view_materialize(&value, ty);
                }
                let tys = self.cx.part_types(ty);
                for (i, t) in tys.into_iter().enumerate() {
                    if !self.cx.is_unit(t) {
                        let f = Proj::Field(self.cx.vir_field(ty, i as u32));
                        self.transfer_in_place(proj(&value, f), t);
                    }
                }
            }
        }
        self.goto(done);
        self.switch_to(done);
        self.leave_kept(entered);
    }

    /// The still-shared counted value `v` (a pointer) of type `ty`: a deep copy made by `copy`
    /// (a fresh, unique graph), after which the sender's reference is released (the count is
    /// above 1: only decremented). With `defer` (`v` is a `ty`, not a cell holding one), a
    /// transfer under way releases it when it ends instead (`defer_release`). A resource
    /// without `clone()` panics instead. `copy` returns the copy finished: nothing that can
    /// panic may run between the release (or its deferral) and the caller storing the copy,
    /// since a cleanup pad then drops the holder's original (the frame owns the transfer's
    /// temporary) and the transfer's end would release it a second time. The copy being
    /// settled is owned by the frame meanwhile (`transfer_owned`), so a pad drops it too.
    pub(super) fn shared_copy(
        &mut self,
        v: Operand,
        ty: TyId,
        defer: bool,
        copy: impl FnOnce(&mut Self, Operand) -> Operand,
    ) -> Operand {
        if self.cx.uncopyable(ty) {
            self.panic_uncopyable(ty);
            return v;
        }
        // The properties `defineProperty` added to it stay with the original (any_added_props.rs).
        if self.added_props() && (self.cx.is_class(ty) || self.cx.is_object(ty)) {
            self.added_copy_refuse(v.clone(), ty);
        }
        let new = copy(self, v.clone());
        // A frozen object's copy is frozen too (#2623).
        if self.cx.freezable(ty) {
            self.copy_frozen_mark(v.clone(), new.clone());
        }
        let (now, done) = (self.new_block(), self.new_block());
        if defer {
            let deferred = self.defer_release(v.clone(), ty);
            self.branch(deferred, done, now);
        } else {
            self.goto(now);
        }
        self.switch_to(now);
        if self.cx.weak_capable(ty) || self.cx.freezable(ty) || self.cx.cycle_class(ty) {
            // A weakly held object's count word is not its count (weak-refs.md), nor a frozen
            // one's (a uniqueness test never sees it unique, frozen_mark.rs), and a
            // tracked one leaves its set or joins one (rc_tracked.rs `release_tracked`): release it with
            // the full sequence, which frees it if this was its last reference.
            let p = self.operand_place(v, Ty::Ptr);
            self.drop_glue(p, ty);
        } else if self.cx.lock_counted(ty) || self.cx.may_be_lasting(ty) {
            // Above 1, or a store object a reader never counted (locks.rs), or one that lasts
            // (rc_lasting.rs).
            self.release_of(v, ty, false, |_| {});
        } else {
            let c = self.count_place(v);
            let n = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Sub, Operand::Copy(c.clone()), cint(1, Ty::U64)),
            );
            self.assign(c, Rvalue::Use(n));
        }
        self.goto(done);
        self.switch_to(done);
        new
    }

    /// In a transfer `xferKeepBegin` started (a `read` callback's value going into its
    /// caller's containers, lower/caller_stores.rs), in read mode, the still-shared lock-set
    /// object `o` of type `ty` stays itself: one the reader did not make (the caller's) gets
    /// the reference the reader held uncounted (the transfer goes on at `done`); one it made
    /// whose parts may hold another's objects uncounted is the caller's from then on, counted
    /// once, for the reference the transfer keeps, and has its parts kept in turn (at `unique`):
    /// the reader's other references borrow it uncounted, as a store object; one it made that
    /// holds no lock-set object stays the reader's (counted, at `done`). Outside such a
    /// transfer it is copied as in any.
    fn keep_callers(
        &mut self,
        o: Operand,
        ty: TyId,
        [done, unique]: [vir::BlockId; 2],
        entered: vir::Local,
    ) -> Option<vir::Local> {
        if !self.cx.lock_counted(ty) {
            self.keep_made_unshared(o, ty, [done, unique], entered);
            return None;
        }
        let keep = self.temp(Ty::U8);
        self.assign(Place::local(keep), Rvalue::Use(cint(0, Ty::U8)));
        self.lk_split(|_| {}, |lw| lw.xfer_keeps(Place::local(keep)));
        let k = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(keep)),
                cint(1, Ty::U8),
            ),
        );
        let (keeping, other) = (self.new_block(), self.new_block());
        self.branch(k, keeping, other);
        self.switch_to(other);
        let go = self.new_block();
        self.share_made(o.clone(), ty, keep, [done, unique, go]);
        self.switch_to(keeping);
        let c = self.count_place(o.clone());
        let mine = self.is_local(&c);
        let (made, theirs) = (self.new_block(), self.new_block());
        self.branch(mine, made, theirs);
        self.switch_to(theirs);
        self.retain(o.clone());
        self.goto(done);
        self.switch_to(made);
        match self.holds_lock_set(ty) {
            // The caller's reference from now on; the readers still reference it, so it and
            // its parts stay their own until the reads end (`lkKeepMade`,
            // `xferKeepShared`).
            true => {
                self.unless_kept_again(o.clone(), done);
                let c = self.count_addr(o);
                self.rw_call(LockCall::LkKeepMade, vec![c], None);
                self.enter_kept(entered);
                self.goto(unique);
            }
            false => self.goto(done),
        }
        self.switch_to(go);
        Some(keep)
    }

    /// The parts of an object kept under one the reader still references are done
    /// (`enter_kept`).
    fn leave_kept(&mut self, entered: vir::Local) {
        let was = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(entered)),
                cint(1, Ty::U8),
            ),
        );
        let (leave, out) = (self.new_block(), self.new_block());
        self.branch(was, leave, out);
        self.switch_to(leave);
        self.rw_call(LockCall::XferKeepShared, vec![cint(0, Ty::U8)], None);
        self.goto(out);
        self.switch_to(out);
    }

    /// The parts of the object being kept go on under an object the reader still references.
    fn enter_kept(&mut self, entered: vir::Local) {
        self.rw_call(LockCall::XferKeepShared, vec![cint(1, Ty::U8)], None);
        self.assign(Place::local(entered), Rvalue::Use(cint(1, Ty::U8)));
    }

    /// In a transfer `xferKeepBegin` started, in read mode, the still-shared object
    /// `o` of type `ty`, which is not a lock-set type (so the reader counts it) but holds
    /// lock-set objects: the reader made it, so it holds nothing of the lock's value (sema
    /// refuses such stores) and stays itself, as in JavaScript, with the caller's reference, and
    /// its parts are kept in turn (at `unique`), staying the readers' own until the reads end.
    /// Outside such a transfer, or for a type holding no lock-set object, the caller goes on
    /// (a copy, as in any transfer).
    fn keep_made_unshared(
        &mut self,
        o: Operand,
        ty: TyId,
        [done, unique]: [vir::BlockId; 2],
        entered: vir::Local,
    ) {
        if !self.holds_lock_set(ty) {
            return;
        }
        let keep = self.temp(Ty::U8);
        self.assign(Place::local(keep), Rvalue::Use(cint(0, Ty::U8)));
        self.lk_split(|_| {}, |lw| lw.xfer_keeps(Place::local(keep)));
        let k = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(keep)),
                cint(1, Ty::U8),
            ),
        );
        let (keeping, other) = (self.new_block(), self.new_block());
        self.branch(k, keeping, other);
        // The reference the transfer was given (counted: not a lock-set type) is the caller's.
        self.switch_to(keeping);
        self.unless_kept_again(o, done);
        self.enter_kept(entered);
        self.goto(unique);
        self.switch_to(other);
    }

    /// In read mode, goes to `done` when a store in these reads kept the object `o` (now moved
    /// on, its count back at 1) as itself already: its parts were kept then, and counting the
    /// caller's objects among them again would leak them (`lkKeptBefore`).
    /// (`entered`: it came here from a keep of its own, which recorded it just now.)
    fn unless_kept_before(&mut self, o: Operand, done: vir::BlockId, entered: vir::Local) {
        let kept = self.temp(Ty::U8);
        self.assign(Place::local(kept), Rvalue::Use(cint(0, Ty::U8)));
        let fresh = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(entered)),
                cint(0, Ty::U8),
            ),
        );
        let (ask, join) = (self.new_block(), self.new_block());
        self.branch(fresh, ask, join);
        self.switch_to(ask);
        self.lk_split(
            |_| {},
            |lw| lw.rw_call(LockCall::LkKeptBefore, vec![o], Some(Place::local(kept))),
        );
        self.goto(join);
        self.switch_to(join);
        let seen = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(kept)),
                cint(1, Ty::U8),
            ),
        );
        let go = self.new_block();
        self.branch(seen, done, go);
        self.switch_to(go);
    }

    /// Goes to `done` when a store in these reads kept the object `o` already: its parts were
    /// kept then, and are not counted again (`lkKeptAgain`).
    fn unless_kept_again(&mut self, o: Operand, done: vir::BlockId) {
        let again = self.temp(Ty::U8);
        self.rw_call(LockCall::LkKeptAgain, vec![o], Some(Place::local(again)));
        let seen = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(again)),
                cint(1, Ty::U8),
            ),
        );
        let first = self.new_block();
        self.branch(seen, done, first);
        self.switch_to(first);
    }

    /// In a transfer `xferShareBegin` started (`keep` is 2: a value sema transferred
    /// out of a `read` callback into its caller's containers), in read mode, the still-shared
    /// object `o` the reader made stays itself, as in JavaScript: the caller's from then on, with
    /// its parts transferred in turn (at `unique`), so what the reader shares with the value
    /// inside it becomes a copy. A later change through the reader's references stops the
    /// program instead of changing only a copy (`lkShareMade`; going to an
    /// outer reader's variable it stays that reader's own). Reached again in the same transfer it stays itself (the transfer map
    /// maps it to itself). Anything else goes on at `go`, as outside such a transfer.
    fn share_made(&mut self, o: Operand, ty: TyId, keep: vir::Local, to: [vir::BlockId; 3]) {
        let [done, unique, go] = to;
        let s = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(keep)),
                cint(2, Ty::U8),
            ),
        );
        let (sharing, made, first) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(s, sharing, go);
        self.switch_to(sharing);
        let c = self.count_place(o.clone());
        let mine = self.is_local(&c);
        self.branch(mine, made, go);
        // Stored outside before in these reads (read_mode.velt `STORED`): the caller's already, its
        // parts transferred then, and unchanged by the reader since.
        self.switch_to(made);
        let c = self.count_place(o.clone());
        let bits = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(
                BinOp::BitAnd,
                Operand::Copy(c),
                cint(crate::lower::rc::STORED, Ty::U64),
            ),
        );
        let stored = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bits, cint(0, Ty::U64)));
        let fresh = self.new_block();
        self.branch(stored, done, fresh);
        self.switch_to(fresh);
        let found = self.temp(Ty::Ptr);
        self.xfer_find(o.clone(), Place::local(found));
        let again = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(found)), o.clone()),
        );
        let seen = self.new_block();
        self.branch(again, seen, first);
        // A copy this transfer made (a part shared within it) or one it kept: no longer the
        // reader's own where the value goes.
        self.switch_to(seen);
        self.leave_read(o.clone(), ty);
        self.goto(done);
        self.switch_to(first);
        let c = self.count_addr(o.clone());
        let glue = cfunc(self.cx.func(Work::Glue(Glue::Drop, ty)));
        self.rw_call(LockCall::LkShareMade, vec![c, o.clone(), glue], None);
        self.xfer_record(o.clone(), o);
        self.goto(unique);
    }

    /// The copy `new` of a `ty` object that a transfer `xferShareBegin` started made in
    /// read mode (`keep` is what `keep_callers` asked): made by the reader, so `LOCAL`, it is
    /// transferred in turn, so it and its parts are no longer the reader's own where the value
    /// goes (as a moved object is), and a later share of the same object (`share_made`) never
    /// takes the caller's references for the reader's.
    fn settle_shared(&mut self, new: Operand, ty: TyId, keep: Option<vir::Local>) -> Operand {
        let Some(keep) = keep else {
            return new;
        };
        let t = Place::local(self.copy_to_temp(new, Ty::Ptr));
        let at = t.clone();
        self.lk_split(
            |_| {},
            |lw| {
                let s = lw.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(
                        BinOp::Eq,
                        Operand::Copy(Place::local(keep)),
                        cint(2, Ty::U8),
                    ),
                );
                let (settle, join) = (lw.new_block(), lw.new_block());
                lw.branch(s, settle, join);
                lw.switch_to(settle);
                lw.transfer_owned(&at, ty);
                lw.goto(join);
                lw.switch_to(join);
            },
        );
        Operand::Copy(t)
    }

    /// Can a part of a `ty` object (counted) refer to a lock-set object?
    pub(in crate::lower) fn holds_lock_set(&mut self, ty: TyId) -> bool {
        let parts = match self.cx.kind(ty) {
            TyKind::Array(e) => vec![e],
            _ => self.cx.part_types(ty),
        };
        parts.into_iter().any(|t| self.cx.reaches_lock_set(t))
    }

    /// Hand the reference to the counted `ty` object `v`, which the transfer under way replaced
    /// by a copy, to std's transfer map: it is released when the transfer ends, so the
    /// object stays alive (and keeps its count) while copies are looked up by address. True if
    /// so; outside a transfer the caller releases it.
    pub(in crate::lower) fn defer_release(&mut self, v: Operand, ty: TyId) -> Operand {
        // Run when this transfer ends, on this thread: in this function's mode.
        let drop = cfunc(self.cx.func_direct(Work::Glue(Glue::Drop, ty), self.mode));
        self.xfer_defer(v, drop)
    }

    /// During a transfer (std's transfer map), the copy already made of the counted object
    /// `p` (non-null) if it is referenced more than once: `hit` runs with that copy (retained)
    /// and must leave the block. Returns what the lookup found, for `record_copy`.
    pub(in crate::lower) fn find_copy(
        &mut self,
        p: Operand,
        ty: TyId,
        hit: impl FnOnce(&mut Self, Operand),
    ) -> Operand {
        let found = Place::local(self.temp(Ty::Ptr));
        self.assign(found.clone(), Rvalue::Use(cint(NO_TRANSFER, Ty::Ptr)));
        let (look, hit_bb, go) = (self.new_block(), self.new_block(), self.new_block());
        let one = self.unique_of(p.clone(), ty);
        self.branch(one, go, look);
        self.switch_to(look);
        self.xfer_open(go);
        self.xfer_find(p, found.clone());
        let f = Operand::Copy(found);
        let n = self.cast_to(f.clone(), Ty::Ptr, Ty::U64);
        let is_copy = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64)),
        );
        self.branch(is_copy, hit_bb, go);
        self.switch_to(hit_bb);
        self.retain(f.clone());
        hit(self, f.clone());
        self.switch_to(go);
        f
    }

    /// Record `new` as the copy of `p` if `find_copy` (which returned `found`) looked during a
    /// transfer and found none.
    pub(in crate::lower) fn record_copy(&mut self, found: Operand, p: Operand, new: Operand) {
        let skip = self.new_block();
        let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, found, cint(0, Ty::Ptr)));
        self.when(none, skip);
        self.xfer_record(p, new);
        self.goto(skip);
        self.switch_to(skip);
    }

    fn transfer_variants(&mut self, place: &Place, ty: TyId) {
        self.for_each_variant(place, ty, |lw, _, parts| {
            for (pp, pt) in parts {
                lw.transfer_in_place(pp, pt);
            }
        });
    }

    fn transfer_option(&mut self, place: &Place, ty: TyId, e: TyId) {
        if self.cx.ty(ty) == Ty::Ptr {
            // Null niche: the payload's own glue checks for null.
            return self.transfer_in_place(place.clone(), e);
        }
        let done = self.new_block();
        let some = self.option_is_some(place, ty);
        self.when(some, done);
        self.transfer_in_place(proj(place, Proj::Field(1)), e);
        self.goto(done);
        self.switch_to(done);
    }

    fn transfer_elems(&mut self, arr: &Place, e: TyId) {
        // A view goes as a plain array of its elements (array_view.rs).
        self.view_materialize(arr, e);
        if !self.cx.transfers(e) {
            return;
        }
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        self.count_loop(k, len, |lw, k| {
            let p = lw.elem_place(arr, k, e);
            lw.transfer_in_place(p, e);
        });
    }

    /// A promise: the runtime transfers its result where it is produced (a started promise
    /// finishes on the task that started it), before anyone on another task can see it. A
    /// lazy one (a `Promise.all` kept as a value) is started first, so this task drives it and
    /// the inputs it reads stay here: the objects, and the holders of shared promises it awaits
    /// (a `Promise.all` over one, #212). A result with nothing counted needs no glue (null), but
    /// the runtime still hears of the promise: a holder of a shared one is handed over.
    fn transfer_promise(&mut self, place: &Place, ty: TyId) {
        // A program that runs no async code holds no promise (a `Promise<T> | null` field of a
        // value held as `any` is `null` there): nothing to hand over, and no executor to call.
        if !self.cx.executor_loaded() {
            return;
        }
        let slot = self.cx.promise_slot(ty);
        let f = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(f.clone());
        self.when(nn, done);
        let unclaimed = self.unclaimed_drop_fn(ty);
        self.sched_job(Job::FutStart, vec![f.clone(), unclaimed], None);
        let g = match self.cx.root_holds_counted(slot) {
            true => self.result_transfer(slot),
            false => cint(0, Ty::Ptr),
        };
        self.sched_job(Job::FutTransfer, vec![f, g], None);
        self.goto(done);
        self.switch_to(done);
    }
}
