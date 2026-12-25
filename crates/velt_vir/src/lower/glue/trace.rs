//! Glue of weak maps (rt_abi.md "Weak references"; docs/internals/design/weak-refs.md):
//!
//! - **Trace** `(obj, visit, ctx)` of a counted type calls `visit(ctx, child, child_trace)` once
//!   for each counted object `obj` refers to through its fields, elements and payloads stored
//!   inline (up to the next counted object), with the child's own trace glue, or null for an
//!   opaque child (a class with a vtable, whose dynamic class may have more fields, or one that
//!   refers to nothing). A function value leads to its closure's environment (trace_env.rs),
//!   and an uncounted object's fields are walked as its owner's (its owner holds the only
//!   reference). Interface values and `shared` values are not looked into: a reference left out
//!   only makes its target look referenced from outside, which keeps it alive (a leak at worst,
//!   never a free of something live).
//!   `TraceIn` is the same walk over an inline value at a pointer (a glue function per type, so
//!   recursive types work).
//! - **WeakRetain / WeakRelease** `(word)` retain and release a weak map value word: a counted
//!   object pointer (or null) for a value type that is one, else the pointer of a counted box
//!   holding the value (strings, unions, tuples, closures; `WeakMapSet` in lower/weak.rs). The
//!   box is weak-capable: an ephemeron cycle can run through it.
//! - **WeakBoxTrace** `(box, visit, ctx)` traces the value in such a box.

use velt_sema::hir::{TyId, TyKind};

use super::{Glue, VtableKey};
use crate::lower::operand::proj;
use crate::lower::weak::WordKind;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// Is a block of the counted type `c` walked in place by the trace glue of the object that
    /// holds the only reference to it (`trace_own_block`)? An array and a record's `RecordShaped`
    /// are, in a program with the cycle collector: one alias of such an array anywhere makes every
    /// array of the type counted, a map's too, and a collection takes a counted block that is no
    /// object of a tracked class for a reference from outside. Not where the weak core walks the
    /// same glue: it marks the blocks on the way to a weak map's key.
    fn traced_in_place(&mut self, c: TyId) -> bool {
        let block = matches!(self.kind(c), TyKind::Array(_)) || self.is_record_shaped(c);
        block
            && self.collects_cycles()
            && !self.weak_graph()
            && !self.lock_counted(c)
            && !self.proxiable(c)
    }

    /// Is `ty` an interface whose tables keep `any` tables, which say what its values hold
    /// (weak_object.rs)?
    fn keeps_any_table(&self, ty: TyId) -> bool {
        match self.kind(ty) {
            TyKind::Dyn(d, _) => {
                !self.is_dynamic(ty) && self.weak_object() && self.boxing.dyn_to_any.contains(&d)
            }
            _ => false,
        }
    }

    /// The glue that walks an inline `ty` value. What a dynamic value holds is told by its
    /// descriptor and what an interface value holds by its table's, whatever their types are, and
    /// the walk compares it with every function type an `any` holds: one glue serves all dynamic
    /// types and one all interfaces.
    fn trace_in_glue(&mut self, ty: TyId) -> (Glue, TyId) {
        if !matches!(self.kind(ty), TyKind::Dyn(..)) {
            (Glue::TraceIn, ty)
        } else if self.is_dynamic(ty) {
            (Glue::TraceIn, self.any_ty())
        } else if self.keeps_any_table(ty) {
            (Glue::TraceTabled, self.any_ty())
        } else {
            (Glue::TraceIn, ty)
        }
    }
}

impl FnLower<'_, '_> {
    /// Trace glue of the counted type `ty`, or null when its objects are opaque.
    pub(in crate::lower) fn trace_fn(&mut self, ty: TyId) -> Operand {
        if !self.cx.object_refers(ty) {
            return cint(0, Ty::Ptr);
        }
        cfunc(self.cx.func(Work::Glue(Glue::Trace, ty)))
    }

    /// Body of `Glue::Trace` for the counted type `ty`.
    pub(super) fn trace_body(
        &mut self,
        obj: vir::Local,
        visit: vir::Local,
        cx: vir::Local,
        ty: TyId,
    ) {
        let o = Place::local(obj);
        let tv = (visit, cx);
        match self.cx.kind(ty) {
            // A class with a vtable: the glue its object's table has (trace_dyn.rs).
            TyKind::Adt(..) if self.cx.is_class(ty) && !self.cx.traceable(ty) => {
                self.trace_by_table(Operand::Copy(o), ty, tv);
            }
            TyKind::Adt(..) if self.cx.is_class(ty) => self.trace_class_fields(&o, ty, tv),
            _ => {
                let payload = self.cx.payload_ty(ty);
                let value = proj(&o, Proj::Deref(payload));
                self.trace_value(value, ty, tv);
            }
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// Body of `Glue::TraceIn`: the inline `ty` value at `p`.
    pub(super) fn trace_in_body(
        &mut self,
        p: vir::Local,
        visit: vir::Local,
        cx: vir::Local,
        ty: TyId,
    ) {
        let place = self.deref_param(p, ty);
        self.trace_value(place, ty, (visit, cx));
        self.terminate(Terminator::Return(unit()));
    }

    /// Body of `Glue::TraceTabled`: the interface value at `p`, read as the `any` (`ty`) it is laid
    /// out like.
    pub(super) fn trace_tabled_body(
        &mut self,
        p: vir::Local,
        visit: vir::Local,
        cx: vir::Local,
        ty: TyId,
    ) {
        let place = self.deref_param(p, ty);
        self.trace_dyn(place, (visit, cx), true);
        self.terminate(Terminator::Return(unit()));
    }

    /// Body of `Glue::WeakBoxTrace`: the `ty` value in the box `bx`.
    pub(super) fn weak_box_trace_body(
        &mut self,
        bx: vir::Local,
        visit: vir::Local,
        cx: vir::Local,
        ty: TyId,
    ) {
        let vt = self.cx.ty(ty);
        let value = proj(&Place::local(bx), Proj::Deref(vt));
        self.trace_part(value, ty, (visit, cx));
        self.terminate(Terminator::Return(unit()));
    }

    /// The fields of the object at `o`, of exactly the class `ty` (its trace glue, or its
    /// table's `Glue::ObjTrace`).
    pub(super) fn trace_class_fields(&mut self, o: &Place, ty: TyId, tv: (vir::Local, vir::Local)) {
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            // A weak field is no edge (weak_fields.rs).
            if self.refers(t) && self.cx.weak_field(ty, i as u32).is_none() {
                let fp = self.field_place(o, ty, i as u32);
                self.trace_part(fp, t, tv);
            }
        }
        self.trace_proxy_target(o, ty, tv);
        self.record_shaped_trace(o, ty, tv);
        if self.cx.is_generator_obj(ty) {
            self.trace_gen_state(o, ty, tv);
        }
    }

    /// Does a `t` value stored inline refer to counted objects the trace glue visits?
    fn refers(&mut self, t: TyId) -> bool {
        self.cx.refers(t)
    }

    /// The parts of the inline (uncounted) `ty` value at `place`, for an object's payload or
    /// `TraceIn`.
    fn trace_value(&mut self, place: Place, ty: TyId, tv: (vir::Local, vir::Local)) {
        match self.cx.kind(ty) {
            TyKind::Array(e) => {
                if self.refers(e) {
                    let k = self.temp(Ty::U64);
                    self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
                    let len = Operand::Copy(proj(&place, Proj::Field(1)));
                    self.count_loop(k, len, |lw, k| {
                        let p = lw.elem_place(&place, k, e);
                        lw.trace_part(p, e, tv);
                    });
                }
            }
            // Null niche (an uncounted class's pointer, `Option<Map<..>>`): the value is the
            // payload, whose own walk tests for null (`trace_uncounted`), as `drop_option` does.
            TyKind::Option(e, _) if self.cx.ty(ty) == Ty::Ptr => self.trace_part(place, e, tv),
            TyKind::Option(e, _) => {
                let done = self.new_block();
                let some = self.option_is_some(&place, ty);
                self.when(some, done);
                self.trace_part(proj(&place, Proj::Field(1)), e, tv);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(..) if self.cx.is_class(ty) => self.trace_uncounted(place, ty, tv),
            // A dynamic value when `object` is weakly held (issue #926) or may be on a cycle a
            // collection walks: its descriptor says.
            TyKind::Dyn(..)
                if self.cx.is_dynamic(ty) && (self.cx.weak_object() || self.cx.traces_any()) =>
            {
                self.trace_dyn(place, tv, false);
            }
            // An interface value whose tables keep `any` tables (weak_object.rs).
            TyKind::Dyn(..) if self.cx.keeps_any_table(ty) => {
                self.trace_dyn(place, tv, true);
            }
            // Any other interface value: its table says which class it holds (trace_dyn.rs).
            TyKind::Dyn(d, _) if !self.cx.is_dynamic(ty) => self.trace_iface(place, d, tv),
            TyKind::Adt(..) | TyKind::Result(..) if self.is_enum(ty) || self.is_result(ty) => {
                if matches!(self.cx.ty(ty), Ty::Agg(_)) {
                    self.for_each_variant(&place, ty, |lw, _, parts| {
                        for (pp, pt) in parts {
                            lw.trace_part(pp, pt, tv);
                        }
                    });
                }
            }
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                let tys = self.cx.part_types(ty);
                for (i, t) in tys.into_iter().enumerate() {
                    if !self.cx.is_unit(t) && self.refers(t) {
                        let f = Proj::Field(self.cx.vir_field(ty, i as u32));
                        self.trace_part(proj(&place, f), t, tv);
                    }
                }
            }
            _ => {}
        }
    }

    /// The uncounted object of class `ty` whose pointer is at `place`: its owner holds the only
    /// reference, so the counted objects its fields refer to are visited as the owner's, each
    /// once. One with a vtable is opaque (`Cx::traceable`). The pointer is null in an object
    /// whose constructor has not stored it yet.
    fn trace_uncounted(&mut self, place: Place, ty: TyId, tv: (vir::Local, vir::Local)) {
        let done = self.new_block();
        self.extras_split((&place, ty), done, |lw, src, _, any| {
            lw.trace_part(src, any, tv)
        });
        let obj = self.temp(Ty::Ptr);
        self.assign(Place::local(obj), Rvalue::Use(Operand::Copy(place)));
        let nn = self.non_null(Operand::Copy(Place::local(obj)));
        self.when(nn, done);
        let o = Place::local(obj);
        if self.cx.traceable(ty) {
            let tys = self.cx.part_types(ty);
            for (i, t) in tys.into_iter().enumerate() {
                if self.refers(t) {
                    let fp = self.field_place(&o, ty, i as u32);
                    self.trace_part(fp, t, tv);
                }
            }
            self.record_shaped_trace(&o, ty, tv);
        } else {
            // One with a vtable may be any class of its hierarchy (trace_dyn.rs).
            self.trace_by_table(Operand::Copy(o), ty, tv);
        }
        self.goto(done);
        self.switch_to(done);
    }

    fn is_result(&self, ty: TyId) -> bool {
        matches!(self.cx.raw_kind(ty), TyKind::Result(..))
    }

    /// One part of type `t` at `place`: visit it when it is a counted object, else walk it.
    pub(in crate::lower) fn trace_part(
        &mut self,
        place: Place,
        t: TyId,
        tv: (vir::Local, vir::Local),
    ) {
        if matches!(self.cx.kind(t), TyKind::FnPtr { .. }) {
            self.trace_fn_value(&place, t, tv);
            return;
        }
        let target = match self.cx.kind(t) {
            _ if self.cx.counted(t) => Some(t),
            TyKind::Option(e, _) if self.cx.ty(t) == Ty::Ptr && self.cx.counted(e) => Some(e),
            _ => None,
        };
        if let Some(c) = target {
            let done = self.new_block();
            self.extras_split((&place, c), done, |lw, src, _, any| {
                lw.trace_part(src, any, tv)
            });
            let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place)));
            let nn = self.non_null(p.clone());
            self.when(nn, done);
            if self.cx.traced_in_place(c) {
                self.trace_own_block(p.clone(), c, tv, done);
            }
            let (p, tf) = match self.cx.proxiable(c) {
                true => self.trace_proxiable(p, c),
                false => {
                    let tf = self.visit_glue(p.clone(), c);
                    (p, tf)
                }
            };
            self.call_visit(tv, p, tf);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        if self.refers(t) {
            let a = self.addr(place);
            let args = vec![
                a,
                Operand::Copy(Place::local(tv.0)),
                Operand::Copy(Place::local(tv.1)),
            ];
            let (glue, t) = self.cx.trace_in_glue(t);
            self.call_glue(glue, t, args);
        }
    }

    /// The counted block `p` of type `c` ([`Cx::traced_in_place`]): where its count is 1, the
    /// reference that led here is its only one, so what it holds is visited as its owner's, and on
    /// to `done`. Another count goes on in the current block, to a visit of the block itself.
    fn trace_own_block(
        &mut self,
        p: Operand,
        c: TyId,
        tv: (vir::Local, vir::Local),
        done: vir::BlockId,
    ) {
        let count = self.count_place(p.clone());
        let own = Rvalue::Binary(BinOp::Eq, Operand::Copy(count), cint(1, Ty::U64));
        let own = self.rvalue_temp(Ty::Bool, own);
        let (inside, shared) = (self.new_block(), self.new_block());
        self.branch(own, inside, shared);
        self.switch_to(inside);
        let o = Place::local(self.temp(Ty::Ptr));
        self.assign(o.clone(), Rvalue::Use(p));
        if self.cx.is_class(c) {
            self.trace_class_fields(&o, c, tv);
        } else {
            let payload = self.cx.payload_ty(c);
            self.trace_value(proj(&o, Proj::Deref(payload)), c, tv);
        }
        self.goto(done);
        self.switch_to(shared);
    }

    /// In the trace glue of the `Proxy` class (#823): its target, an `any`, when its table is
    /// that of a type the program converts a proxy to (`Cx::proxy_traced_as`), visited with
    /// that type's trace glue; any other target is left out (a leak at worst). So a weak map
    /// entry whose value is a proxy of its key (a `raw -> proxy` cache) is an ephemeron cycle
    /// like any other.
    ///
    /// When `object` is weakly held, the field walk has already visited a target whose weak
    /// word says it is a counted object (`trace_dyn`); it is visited here only otherwise, so
    /// each reference is counted once (a second visit made a live key look dead, #1223).
    fn trace_proxy_target(&mut self, o: &Place, ty: TyId, tv: (vir::Local, vir::Local)) {
        let cands = self.cx.proxy_traced_as(None, ty);
        if cands.is_empty() {
            return;
        }
        let walked = self.cx.adt_field_tys(ty).first().copied();
        let walked = walked.is_some_and(|t| self.refers(t));
        let target = self.field_place(o, ty, 0);
        let data = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&target, Proj::Field(0)))),
        );
        let table = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&target, Proj::Field(1)))),
        );
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let done = self.new_block();
        if walked {
            let has_table = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Ne, table.clone(), cint(0, Ty::Ptr)),
            );
            let (check, go) = (self.new_block(), self.new_block());
            self.branch(has_table, check, go);
            self.switch_to(check);
            let word = self.dispatch(table.clone(), crate::lower::weak_object::SLOT_WEAK);
            let unseen =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, cint(0, Ty::Ptr)));
            self.branch(unseen, go, done);
            self.switch_to(go);
        }
        for c in cands {
            let want = self.vtable_addr(VtableKey::Impl(imp, c));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let tf = self.visit_glue(data.clone(), c);
            self.call_visit(tv, data.clone(), tf);
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// The object to visit for the pointer `p` of the proxiable type `c`, and its trace glue: a
    /// typed proxy's `Proxy` object (untagged) with the `Proxy` class's.
    fn trace_proxiable(&mut self, p: Operand, c: TyId) -> (Operand, Operand) {
        let (obj, tf) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        let t = self.proxy_tagged(p.clone());
        let (cold, hot, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(t, cold, hot);
        self.switch_to(cold);
        let u = self.proxy_untag(p.clone());
        self.assign(Place::local(obj), Rvalue::Use(u));
        let pty = self.cx.proxy_class_ty();
        let pf = self.trace_fn(pty);
        self.assign(Place::local(tf), Rvalue::Use(pf));
        self.goto(join);
        self.switch_to(hot);
        self.assign(Place::local(obj), Rvalue::Use(p.clone()));
        let f = self.visit_glue(p, c);
        self.assign(Place::local(tf), Rvalue::Use(f));
        self.goto(join);
        self.switch_to(join);
        (
            Operand::Copy(Place::local(obj)),
            Operand::Copy(Place::local(tf)),
        )
    }

    /// Body of `Glue::WeakRetain` for map values of type `ty`.
    pub(super) fn weak_retain_body(&mut self, w: vir::Local, _ty: TyId) {
        let p = self.cast_to(Operand::Copy(Place::local(w)), Ty::U64, Ty::Ptr);
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        self.retain(p);
        self.goto(done);
        self.switch_to(done);
        self.terminate(Terminator::Return(unit()));
    }

    /// Body of `Glue::WeakRelease` for map values of type `ty`.
    pub(super) fn weak_release_body(&mut self, w: vir::Local, ty: TyId) {
        let p = self.cast_to(Operand::Copy(Place::local(w)), Ty::U64, Ty::Ptr);
        match self.word_kind(ty) {
            WordKind::Direct(_) => {
                let place = self.operand_place(p, Ty::Ptr);
                self.drop_glue(place, ty);
            }
            _ => {
                let done = self.new_block();
                let nn = self.non_null(p.clone());
                self.when(nn, done);
                self.release_weak_box(p, ty);
                self.goto(done);
                self.switch_to(done);
            }
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// Release the (non-null) weak map box `bx` holding a `ty` value.
    pub(in crate::lower) fn release_weak_box(&mut self, bx: Operand, ty: TyId) {
        let vt = self.cx.ty(ty);
        let q = bx.clone();
        self.release_as(bx, true, |lw| {
            if lw.cx.needs_drop(ty) {
                let bp = lw.operand_place(q.clone(), Ty::Ptr);
                lw.drop_glue(proj(&bp, Proj::Deref(vt)), ty);
            }
            lw.counted_free(q, vt);
        });
    }
}

impl FnLower<'_, '_> {
    /// `visit(ctx, child, child_trace)` of the trace glue's context `tv` (its `visit` and `ctx`
    /// parameters): std's weak core's callback (std/lang/hooks/weak_graph.velt), a function of
    /// three 64-bit words on every target, so each pointer is passed widened (on wasm32 an
    /// indirect call must match the callee's signature).
    pub(in crate::lower) fn call_visit(
        &mut self,
        tv: (vir::Local, vir::Local),
        child: Operand,
        child_trace: Operand,
    ) {
        let visit = Operand::Copy(Place::local(tv.0));
        let args = [Operand::Copy(Place::local(tv.1)), child, child_trace]
            .map(|a| self.cast_to(a, Ty::Ptr, Ty::U64));
        self.call_entry(visit, args.to_vec(), vec![Ty::U64; 3], Ty::Unit);
    }
}
