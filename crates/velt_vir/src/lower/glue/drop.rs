//! Drop glue bodies. Every type's all-zero value is a valid "nothing to release" state (null
//! pointers are checked), which lets objects be zero-initialized before their constructor runs.
//! A struct/class with a `[Symbol.dispose]()` hook (`AdtDef::dispose`) runs it before its fields drop.

use velt_sema::hir::{self, TyId, TyKind};

use super::{Glue, SLOT_DROP};
use crate::lower::operand::proj;
use crate::lower::rw_calls::LockCall;
use crate::lower::{cfunc, cint, ice, unit, DropEntry, FnLower, LkMode, ScopeKind, Work};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Emit a switch over the variants of the tagged enum/result value at `place`; `each` is
    /// called in each variant's block with (variant index, payload places + types).
    pub(in crate::lower) fn for_each_variant(
        &mut self,
        place: &Place,
        ty: TyId,
        each: impl FnMut(&mut Self, u32, Vec<(Place, TyId)>),
    ) {
        self.each_variant(place, ty, false, each);
    }

    /// [`Self::for_each_variant`] where each case produces a value the code after the join
    /// uses: a tag outside the variants (only `undefined`'s occurs, which stops: `no_member`)
    /// doesn't jump to the join, so that no path reaches it without the value.
    pub(in crate::lower) fn for_each_variant_total(
        &mut self,
        place: &Place,
        ty: TyId,
        each: impl FnMut(&mut Self, u32, Vec<(Place, TyId)>),
    ) {
        self.each_variant(place, ty, true, each);
    }

    pub(in crate::lower) fn each_variant(
        &mut self,
        place: &Place,
        ty: TyId,
        total: bool,
        mut each: impl FnMut(&mut Self, u32, Vec<(Place, TyId)>),
    ) {
        let n = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len(),
            _ => 2,
        };
        let join = self.new_block();
        let mut cases = vec![];
        let blocks: Vec<vir::BlockId> = (0..n).map(|_| self.new_block()).collect();
        for (v, b) in blocks.iter().enumerate() {
            cases.push((v as i128, *b));
        }
        let tag = Operand::Copy(proj(place, Proj::Field(0)));
        let default = match total {
            false => join,
            true => self.new_block(),
        };
        self.terminate(Terminator::Switch {
            value: tag,
            cases,
            default,
        });
        if total {
            self.switch_to(default);
            self.no_member(ty);
        }
        for (v, b) in blocks.into_iter().enumerate() {
            self.switch_to(b);
            let view = self.cx.view(ty, v as u32);
            let vp = proj(place, Proj::Cast(view));
            let mut parts = vec![];
            let mut field = 1;
            for t in self.cx.variant_tys(ty, v as u32) {
                if !self.cx.is_unit(t) {
                    parts.push((proj(&vp, Proj::Field(field)), t));
                    field += 1;
                }
            }
            each(self, v as u32, parts);
            self.goto(join);
        }
        self.switch_to(join);
    }

    /// Release the object `obj` of the class `ty`, which is not null.
    fn drop_class(&mut self, obj: Operand, ty: TyId, d: hir::DefId) {
        if self.cx.counted(ty) {
            let o = obj.clone();
            let weak = self.cx.weak_capable(ty);
            self.release_of(obj, ty, weak, |lw| lw.drop_object(o, ty, d));
        } else {
            self.drop_object(obj, ty, d);
        }
    }

    /// `Glue::ExtrasDrop`, bracketed (drop_depth.rs): the kept keys of an object, at `*p`, an `ExtraKeys` or a source object
    /// (extra_tags.rs).
    pub(super) fn extras_drop_body(&mut self, p: vir::Local, ty: TyId) {
        let place = self.deref_param(p, ty);
        let at = place.clone();
        self.bracket(
            |lw| lw.queue_value(at, ty),
            |lw| {
                let done = lw.new_block();
                lw.extras_split((&place, ty), done, |lw, src, _, any| lw.drop_glue(src, any));
                if let TyKind::Adt(d, _) = lw.cx.kind(ty) {
                    let obj = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place)));
                    lw.drop_class(obj, ty, d);
                }
                lw.goto(done);
                lw.switch_to(done);
            },
        );
        self.terminate(Terminator::Return(unit()));
    }

    /// What the drop of the struct or tuple `ty` at `place` does before its parts': its
    /// `[Symbol.dispose]()`, and a lock gives up its set.
    pub(super) fn before_parts_drop(&mut self, place: &Place, ty: TyId) {
        let this = self.addr(place.clone());
        self.call_dispose(this, ty);
        if self.cx.is_lock(ty) {
            self.lock_set_gone(place, ty);
        }
    }

    /// Release the parts of the value at `place` (the structural step behind `Glue::Drop`).
    pub(super) fn drop_expand(&mut self, place: &Place, ty: TyId) {
        if self.cx.boxed(ty) {
            return self.drop_boxed(place, ty, |lw, v| lw.drop_inline(v, ty));
        }
        match self.cx.kind(ty) {
            TyKind::Str => self.str_drop(place.clone()),
            TyKind::Adt(d, _) if self.cx.is_class(ty) => {
                let done = self.new_block();
                let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                let nn = self.non_null(obj.clone());
                self.when(nn, done);
                if self.cx.is_extra_keys(ty) {
                    let p = self.read_addr(place.clone(), Ty::Ptr);
                    self.call_glue(Glue::ExtrasDrop, ty, vec![p]);
                } else {
                    self.drop_class(obj, ty, d);
                }
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(..) if matches!(self.cx.ty(ty), Ty::Agg(_)) && self.is_enum(ty) => {
                self.for_each_variant(place, ty, |lw, _, parts| {
                    for (pp, pt) in parts {
                        lw.drop_glue(pp, pt);
                    }
                });
            }
            TyKind::Result(..) => {
                self.for_each_variant(place, ty, |lw, _, parts| {
                    for (pp, pt) in parts {
                        lw.drop_glue(pp, pt);
                    }
                });
            }
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                self.before_parts_drop(place, ty);
                let tys = self.cx.part_types(ty);
                for (i, t) in tys.into_iter().enumerate() {
                    if self.cx.needs_drop(t) {
                        let fp = self.field_place(place, ty, i as u32);
                        self.drop_part(fp, ty, i as u32, t);
                    }
                }
            }
            TyKind::Option(e, _) => self.drop_option(place, ty, e),
            TyKind::Array(e) => self.drop_array(place, e),
            TyKind::Shared(e) => self.drop_shared(place, e),
            TyKind::Promise(..) => {
                let f = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                let done = self.new_block();
                let nn = self.non_null(f.clone());
                self.when(nn, done);
                self.fut_drop_call(vec![f]);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::FnPtr { .. } | TyKind::Closure(_) => self.drop_closure(place, ty),
            TyKind::Dyn(..) => {
                let vt = self.rvalue_temp(
                    Ty::Ptr,
                    Rvalue::Use(Operand::Copy(proj(place, Proj::Field(1)))),
                );
                let done = self.new_block();
                let nn = self.non_null(vt.clone());
                self.when(nn, done);
                let f = self.dispatch(vt, SLOT_DROP);
                let data = Operand::Copy(proj(place, Proj::Field(0)));
                self.drop_through(f, data, ty);
                self.goto(done);
                self.switch_to(done);
            }
            _ => {}
        }
    }

    /// Drop the fields of the class object `obj` and free it (through its vtable when the
    /// hierarchy has one, so a subclass held as its base releases the whole object).
    fn drop_object(&mut self, obj: Operand, ty: TyId, d: velt_sema::hir::DefId) {
        if self.disposes_kept(ty) && !self.cx.has_subclasses(d) {
            return self.drop_kept_exact(obj, ty);
        }
        if self.cx.has_header(d) {
            let vt = self.obj_vtable(obj.clone(), ty);
            let f = self.dispatch(vt, SLOT_DROP);
            self.drop_through(f, obj, ty);
        } else {
            self.call_glue(Glue::ObjDrop, ty, vec![obj]);
        }
    }

    /// Calls `drop`, a table's drop entry, for the object `obj` of type `ty`. It asks the thread's
    /// mode: for an object that counts as the caller's (`LkMode::Deferred`) it is told so.
    fn drop_through(&mut self, drop: Operand, obj: Operand, ty: TyId) {
        let holds = self.cx.reaches_lock_set(ty) || self.cx.is_dynamic(ty);
        let caller = self.mode == LkMode::Deferred && holds;
        self.step_as_caller(caller, |lw| {
            lw.call_entry(drop, vec![obj], vec![Ty::Ptr], Ty::Unit);
            unit()
        });
    }

    /// `dropDisposed(x)` (hir `Intrinsic::DropDisposed`) of the class object at `place` (or
    /// `null`): dropped as `drop_expand` drops it, without the `[Symbol.dispose]()` hook a
    /// `using` cleanup called just before. Its count is released: it was the only reference,
    /// except for a class whose hook may keep `this` (`isUnique` is true for one, rc.rs), where
    /// the hook may have stored `this` or another reference holds the object; then it lives on
    /// with its class's `Disposed` table, and its last drop frees it without running the hook
    /// again (glue/dispose_keeps.rs).
    pub(in crate::lower) fn drop_disposed(&mut self, place: &Place, ty: TyId) {
        let ty = match self.cx.kind(ty) {
            TyKind::Option(e, _) if self.cx.ty(ty) == Ty::Ptr => e,
            _ => ty,
        };
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            ice("dropDisposed of a value that is not a class object")
        };
        if !self.cx.is_class(ty) || self.cx.ty(ty) != Ty::Ptr {
            ice("dropDisposed of a value that is not a class object");
        }
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(obj.clone());
        self.when(nn, done);
        let o = obj.clone();
        let free = move |lw: &mut Self| {
            if lw.cx.has_header(d) {
                let vt = lw.obj_vtable(o.clone(), ty);
                let f = lw.dispatch(vt, super::vtable::SLOT_DROP_DISPOSED);
                lw.call_entry(f, vec![o], vec![Ty::Ptr], Ty::Unit);
            } else {
                lw.call_glue(Glue::ObjDropDisposed, ty, vec![o]);
            }
        };
        // The glue of a class whose hook may keep `this` sees its count (glue/dispose_keeps.rs),
        // or this code does it in place for a class with no subclass, or whose tables link to
        // their `Disposed` tables (`Cx::disposed_link_slot`).
        if self.disposes_kept(ty) && !self.cx.has_subclasses(d) {
            self.kept_or_free_exact(obj, ty);
        } else if self.disposes_kept(ty) {
            if !self.kept_or_free_classes(obj.clone(), ty) {
                free(self);
            }
        } else if self.cx.counted(ty) {
            let weak = self.cx.weak_capable(ty);
            self.release_of(obj, ty, weak, free);
        } else {
            free(self);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Drop the inline value of a boxed array / object type (`dispose()` first).
    pub(super) fn drop_inline(&mut self, v: &Place, ty: TyId) {
        if let TyKind::Array(e) = self.cx.kind(ty) {
            return self.drop_array(v, e);
        }
        if self.cx.tuple_view(ty) {
            // A view's object and table entry (tuple_view.rs); its elements drop as a tuple's.
            self.tuple_view_drop(v, ty);
        }
        let this = self.addr(v.clone());
        self.call_dispose(this, ty);
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            if !self.cx.is_unit(t) && self.cx.needs_drop(t) {
                let f = Proj::Field(self.cx.vir_field(ty, i as u32));
                self.drop_part(proj(v, f), ty, i as u32, t);
            }
        }
    }

    /// Drop part `i` (at `fp`, of type `t`) of a value of type `ty`. A field held out of line
    /// (`FieldDef::cell`) is tested here and its cell dropped through the cell type's own glue,
    /// so the value's drop stays small for the objects never given the field (cell_fields.rs).
    fn drop_part(&mut self, fp: Place, ty: TyId, i: u32, t: TyId) {
        let Some((cell, _)) = self.cx.cell_field(ty, i) else {
            return self.drop_glue(fp, t);
        };
        let present = self.option_is_some(&fp, t);
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(present, yes, done);
        self.switch_to(yes);
        let ptr = self.some_payload(&fp, t);
        self.drop_glue(ptr, cell);
        self.goto(done);
        self.switch_to(done);
    }

    pub(in crate::lower) fn is_enum(&self, ty: TyId) -> bool {
        match self.cx.raw_kind(ty) {
            TyKind::Adt(d, _) => matches!(self.cx.hir.def(*d), velt_sema::hir::Def::Enum(_)),
            _ => false,
        }
    }

    fn drop_option(&mut self, place: &Place, ty: TyId, e: TyId) {
        if self.cx.ty(ty) == Ty::Ptr {
            // Null niche: the payload's own drop glue checks for null.
            self.drop_glue(place.clone(), e);
            return;
        }
        let done = self.new_block();
        let some = self.option_is_some(place, ty);
        self.when(some, done);
        self.drop_glue(proj(place, Proj::Field(1)), e);
        self.goto(done);
        self.switch_to(done);
    }

    pub(in crate::lower) fn drop_array(&mut self, arr: &Place, e: TyId) {
        self.drop_array_then(arr, e, |lw| lw.free_buffer(arr, e));
    }

    /// Drops the elements of `arr`; `end` does what is to be done with its buffer.
    pub(in crate::lower) fn drop_array_then(
        &mut self,
        arr: &Place,
        e: TyId,
        end: impl FnOnce(&mut Self),
    ) {
        // A view releases its view object instead (array_view.rs).
        self.view_drop(arr, e, |lw| {
            if lw.cx.needs_drop(e) {
                let k = lw.temp(Ty::U64);
                lw.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
                // An element's drop that panics (a dispose) leaves the elements after it and the
                // buffer to the pad (cleanup.rs), as a consumed array's are.
                let rest = lw.temp(Ty::U64);
                let len = lw.owned_len(arr, e);
                lw.count_loop(k, len, |lw, k| {
                    let next = Rvalue::Binary(vir::BinOp::Add, k.clone(), cint(1, Ty::U64));
                    lw.assign(Place::local(rest), next);
                    let held = lw.pads.popped.len();
                    lw.pads.popped.push(DropEntry::ConsumedArray {
                        arr: arr.clone(),
                        next: rest,
                        elem: e,
                    });
                    let p = lw.elem_place(arr, k, e);
                    lw.drop_glue(p, e);
                    lw.pads.popped.truncate(held);
                });
            }
            end(lw);
        });
    }

    /// How many elements of `arr` its drop drops: all, but none of an array of strings over memory it
    /// doesn't own (capacity 0). Only a loop over a shaped record's keys makes one
    /// (`recordShapedLoopKeys`), whose keys are read-only data that a drop would clear.
    fn owned_len(&mut self, arr: &Place, e: TyId) -> Operand {
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        if !self.cx.has_record_shapes() || !matches!(self.cx.kind(e), TyKind::Str) {
            return len;
        }
        let owned = self.temp(Ty::U64);
        self.assign(Place::local(owned), Rvalue::Use(cint(0, Ty::U64)));
        let cap = Operand::Copy(proj(arr, Proj::Field(2)));
        let owns = Rvalue::Binary(vir::BinOp::Ne, cap, cint(0, Ty::U64));
        let owns = self.rvalue_temp(Ty::Bool, owns);
        let done = self.new_block();
        self.when(owns, done);
        self.assign(Place::local(owned), Rvalue::Use(len));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(owned))
    }

    fn drop_shared(&mut self, place: &Place, e: TyId) {
        let bx = self.cx.shared_box(e);
        let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(ptr.clone());
        self.when(nn, done);
        self.rc_dec(ptr.clone(), done);
        let bp = self.operand_place(ptr.clone(), Ty::Ptr);
        self.drop_glue(
            proj(&proj(&bp, Proj::Deref(Ty::Agg(bx))), Proj::Field(1)),
            e,
        );
        self.free(ptr, Ty::Agg(bx));
        self.goto(done);
        self.switch_to(done);
    }

    /// The drop entry of environment `env` (closure.rs `ENV_HEADER`).
    pub(super) fn env_drop_entry(&mut self, env: Operand) -> Operand {
        let hdr = self.cx.closure_agg();
        let ep = self.operand_place(env, Ty::Ptr);
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(
                &proj(&ep, Proj::Deref(Ty::Agg(hdr))),
                Proj::Field(0),
            ))),
        )
    }

    /// `{ code, env }`: call the env's drop function (heap envs only; stack envs have none).
    /// One the counts outside read mode hold (`LkMode::Deferred`) goes once the reads end: its
    /// drop function asks the thread's mode, and in read mode would leave what it captured
    /// counted.
    fn drop_closure(&mut self, place: &Place, ty: TyId) {
        let (env, _) = self.closure_env(place);
        let done = self.new_block();
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        let f = self.env_drop_entry(env.clone());
        let has = self.non_null(f.clone());
        self.when(has, done);
        if self.mode == LkMode::Deferred {
            // An environment in a frame has no transfer entry, and doesn't outlive it.
            let t = self.env_transfer_entry(env.clone());
            let heap = self.non_null(t);
            let (later, now) = (self.new_block(), self.new_block());
            self.branch(heap, later, now);
            self.switch_to(later);
            let glue = cfunc(self.cx.func(Work::Glue(Glue::EnvRelease, ty)));
            self.rw_call(LockCall::FreeAfterReads, vec![env.clone(), glue], None);
            self.goto(done);
            self.switch_to(now);
        }
        self.call_entry(f, vec![env], vec![Ty::Ptr], Ty::Unit);
        self.goto(done);
        self.switch_to(done);
    }

    /// Run the type's `[Symbol.dispose]()` hook (if it has one) on the value `this` points to (the
    /// object pointer for classes), before its fields are dropped.
    pub(super) fn call_dispose(&mut self, this: Operand, ty: TyId) {
        self.leave_views(this.clone(), ty);
        self.call_dispose_hook(this, ty);
    }

    /// What a value of type `ty` holds outside its fields and gives up before they drop: a view's
    /// source, a shaped record's slots. A slot's value may run a dispose hook of the program, which
    /// is held from collecting like any other (`call_dispose_hook`).
    pub(super) fn leave_views(&mut self, this: Operand, ty: TyId) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        // A view leaves the cache of views (any_view.rs).
        self.proxy_unview(this.clone(), d);
        // A record view leaves it too, and releases its source (record_view.rs).
        if self.cx.record_view(ty) {
            let r = self.record_place(this.clone());
            self.record_view_drop(&r, ty);
        }
        // A shaped record releases its shape and slots (record_shaped.rs).
        if self.cx.record_shaped(ty) {
            let r = self.record_place(this);
            self.record_shaped_drop(&r, ty);
        }
    }

    /// The hook alone (`call_dispose`). It may allocate while the drop it is part of is under way:
    /// no collection starts until it returns.
    pub(super) fn call_dispose_hook(&mut self, this: Operand, ty: TyId) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let Some(m) = self.cx.dispose_of(d) else {
            return;
        };
        self.held_from_collecting(|lw| lw.dispose_hook_call(this, ty, m));
    }

    fn dispose_hook_call(&mut self, this: Operand, ty: TyId, m: velt_sema::hir::DefId) {
        let targs = self.cx.method_targs(m, ty);
        let (ret, throws) = self.cx.call_sig(m, &targs);
        let f = self.cx.func_for_direct(m, targs.clone(), self.mode);
        if throws.is_none() {
            self.call(vir::Callee::Func(f), vec![this], None, false);
            return;
        }
        // A drop has nowhere to throw to: an error out of the hook is uncaught (`Uncaught …`,
        // exit 1), as one out of a module state initializer is. The hook takes its error's
        // out-pointer, so the call is a throwing function's.
        self.push_scope(ScopeKind::Uncaught);
        let v = self.finish_call(vir::Callee::Func(f), vec![this], ret, throws);
        self.scopes.pop();
        if let Operand::Copy(p) = v {
            self.drop_glue(p, ret);
        }
    }

    /// The object drop of class `ty`: a loop over its self fields (drop_chain.rs) or one
    /// field after the other, each bracketed for the runtime when it can nest (drop_depth.rs).
    pub(super) fn obj_drop_body(&mut self, obj: vir::Local, ty: TyId) {
        if self.disposes_kept(ty) {
            return self.kept_obj_drop_body(obj, ty);
        }
        if let Some(chain) = self.cx.drop_chain(ty) {
            self.obj_drop_chain_body(obj, ty, chain);
        } else {
            let p = Place::local(obj);
            // A dispose that panics leaves the fields and the memory to the pad (cleanup.rs), and
            // so does a field's drop that panics (a dispose further down), the fields after it.
            let held = self.pads.popped.len();
            self.pads
                .popped
                .push(DropEntry::Disposing(p.clone(), ty, 0));
            self.call_dispose(Operand::Copy(p.clone()), ty);
            let tys = self.cx.part_types(ty);
            for (i, t) in tys.into_iter().enumerate() {
                let rest = DropEntry::Disposing(p.clone(), ty, i as u32 + 1);
                *self
                    .pads
                    .popped
                    .last_mut()
                    .unwrap_or_else(|| ice("no pad entry")) = rest;
                self.drop_field(&p, ty, i as u32, t, None);
            }
            self.pads.popped.truncate(held);
            self.object_free(Operand::Copy(p), ty);
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// `Glue::ObjDropDisposed`: [`Self::obj_drop_body`] without the hook, which a `using`
    /// cleanup called (`drop_disposed`): the fields one after the other, then the memory.
    pub(super) fn obj_drop_disposed_body(&mut self, obj: vir::Local, ty: TyId) {
        // A hook that may have kept the object (glue/dispose_keeps.rs).
        if self.disposes_kept(ty) {
            self.kept_or_free(obj, ty);
        }
        let p = Place::local(obj);
        let held = self.pads.popped.len();
        self.pads
            .popped
            .push(DropEntry::Disposing(p.clone(), ty, 0));
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            let rest = DropEntry::Disposing(p.clone(), ty, i as u32 + 1);
            *self
                .pads
                .popped
                .last_mut()
                .unwrap_or_else(|| ice("no pad entry")) = rest;
            self.drop_field(&p, ty, i as u32, t, None);
        }
        self.pads.popped.truncate(held);
        self.object_free(Operand::Copy(p), ty);
        self.terminate(Terminator::Return(unit()));
    }

    /// Drop field `f` (of type `t`) of the class `ty` object at `obj`, bracketed when it can
    /// lead back to a `ty` object other than through the self fields `chain` loops over.
    pub(super) fn drop_field(
        &mut self,
        obj: &Place,
        ty: TyId,
        f: u32,
        t: TyId,
        chain: Option<&super::drop_chain::Chain>,
    ) {
        let fp = self.field_place(obj, ty, f);
        if self.cx.weak_field(ty, f).is_some() {
            // Gives up its slot (weak_fields.rs): the target is not the object's to drop.
            self.weak_field_drop(fp, t);
            return;
        }
        let reenters = self.cx.field_drop_reenters(ty, f, t, chain);
        if reenters {
            self.drop_field_bracketed(fp, t);
        } else if self.cx.boxed(t) && self.view_mirror_field(ty, f) {
            // Not the view type's drop, which drops views (array_view.rs `view_drop_body`).
            let at = self.addr(fp);
            self.call_glue(super::Glue::MirrorDrop, t, vec![at]);
        } else {
            self.drop_glue(fp, t);
        }
    }

    /// Interface value data: class objects and boxed values are their own data pointer; others
    /// are in a heap box of their own.
    pub(super) fn dyn_drop_body(&mut self, data: vir::Local, ty: TyId) {
        if self.cx.is_class(ty) || self.cx.boxed(ty) {
            self.drop_glue(Place::local(data), ty);
        } else if self.cx.shared_dyn_box(ty) {
            // A shared box (any_borrowed.rs): the last reference drops and frees it. The
            // immortal `undefined` or `null` (`Cx::immortal_box`) has no count and is never freed.
            let vt = self.cx.ty(ty);
            let d = Operand::Copy(Place::local(data));
            let skip = self.unless_immortal_box(d.clone(), ty);
            self.release(d.clone(), |lw| {
                let p = lw.deref_param(data, ty);
                lw.drop_glue(p, ty);
                lw.counted_free(d, vt);
            });
            if let Some(done) = skip {
                self.goto(done);
                self.switch_to(done);
            }
        } else {
            let vt = self.cx.ty(ty);
            // The immortal `undefined` or `null` (`Cx::immortal_box`) is never freed.
            let d = Operand::Copy(Place::local(data));
            let skip = self.unless_immortal_box(d, ty);
            let p = self.deref_param(data, ty);
            self.drop_glue(p, ty);
            self.free(Operand::Copy(Place::local(data)), vt);
            if let Some(done) = skip {
                self.goto(done);
                self.switch_to(done);
            }
        }
        self.terminate(Terminator::Return(unit()));
    }
}
