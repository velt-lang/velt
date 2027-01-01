//! Place expressions: field access (struct fields inline, class fields through the object
//! pointer, `shared<T>` through its box), array indexing and option payloads (assign.rs assigns
//! to them).

use std::collections::VecDeque;
use std::rc::Rc;

use velt_sema::hir::{self, LocalId, Pat, PatKind, TyId, TyKind, UseMode};

use super::array_view_index::Reach;
use super::async_fn::BoxHold;
use super::instance_unions::VariantAt;
use super::operand::proj;
use super::{ice, unit, FnLower};
use crate::vir::{Operand, Place, Proj, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Place of field `index` of a value of concrete type `ty` stored at `base`.
    pub(super) fn field_place(&mut self, base: &Place, ty: TyId, index: u32) -> Place {
        if matches!(self.cx.raw_kind(ty), TyKind::Adt(..) | TyKind::Tuple(_))
            && self.cx.proxiable(ty)
        {
            self.proxy_field_guard(base, ty, index);
        }
        self.unguarded_field_place(base, ty, index)
    }

    /// [`Self::field_place`] where the value isn't a proxy, or the place is not read.
    pub(super) fn unguarded_field_place(&mut self, base: &Place, ty: TyId, index: u32) -> Place {
        match *self.cx.raw_kind(ty) {
            TyKind::Adt(..) if self.cx.is_class(ty) => {
                let obj = self.cx.obj_agg(ty);
                let base = self.retained_hop(base, ty);
                let p = proj(&base, Proj::Deref(Ty::Agg(obj)));
                proj(&p, Proj::Field(self.cx.vir_field(ty, index)))
            }
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                let value = self.field_content(base, ty, index);
                proj(&value, Proj::Field(self.cx.vir_field(ty, index)))
            }
            TyKind::Shared(inner) => {
                let bx = self.cx.shared_box(inner);
                let p = proj(base, Proj::Deref(Ty::Agg(bx)));
                let v = proj(&p, Proj::Field(1));
                self.field_place(&v, inner, index)
            }
            ref k => ice(format_args!("field access on {k:?}")),
        }
    }

    /// `base.index` as a value, its slot not tested (`unset_reads.rs` `field_expr` tests it).
    pub(super) fn field_expr_untested(
        &mut self,
        base: &hir::Expr,
        index: u32,
        mode: UseMode,
    ) -> Operand {
        if let Some(part) = self.fixed_part(base, index) {
            return part;
        }
        let bty = self.sub(base.ty);
        let write = std::mem::take(&mut self.owner_write);
        if self.cx.is_set_fn(bty, index) {
            return self.set_fn_read(base, bty);
        }
        self.cx.note_proxy_read(bty, index);
        if self.cx.trapped_field(bty, index) && !self.is_spread_source(base) {
            return match self.is_unit_field(bty, index) {
                true => self.proxy_unit_field_read(base, bty, index),
                false => self.proxy_field_read(base, bty, index, mode),
            };
        }
        if let Some(v) = self.weak_field_expr(base, bty, index) {
            return v;
        }
        if mode == UseMode::Move {
            let fty = self.cx.member_ty(bty, index);
            self.cx.note_part_out(bty, fty);
        }
        if mode == UseMode::Move && (self.counted_part(base) || self.in_module_state(base)) {
            // Other owners still see the field (semantics stage 2): share it instead.
            let v = self.field_expr(base, index, UseMode::Borrow);
            let fty = self.cx.member_ty(bty, index);
            let s = self.share_value(v, fty);
            return self.own_value(s, fty);
        }
        if self.is_unit_field(bty, index) {
            self.expr(base);
            return unit();
        }
        if mode == UseMode::Move {
            if let hir::ExprKind::Local(id, _) = &base.kind {
                let info = &self.info[id.0 as usize];
                if info.droppable && !info.zero_parts {
                    let lp = self.local_place(*id);
                    let p = self.field_place(&lp, bty, index);
                    self.mark_field_moved(*id, index);
                    return Operand::Copy(p);
                }
            }
            if let Some(id) = member_root(base).filter(|id| self.info[id.0 as usize].droppable) {
                return self.move_member_field(base, bty, index, id);
            }
            if part_root(base).is_some_and(|id| self.info[id.0 as usize].droppable) {
                let v = self.expr(base);
                let bp = self.place_of(v, bty);
                let fp = self.field_place(&bp, bty, index);
                let fty = self.cx.member_ty(bty, index);
                return self.take_part(fp, fty);
            }
        }
        if mode == UseMode::Copy && !write {
            if let Some(v) = self.read_through_cast(base, bty, index) {
                return v;
            }
        }
        if mode == UseMode::Copy {
            if let Some(v) = self.any_field_read(base, bty, index) {
                return v;
            }
        }
        let hold = match self.proj_hold.take() {
            Some(h) => h,
            // A part that is not a number goes on being read where it is (passed on, looped
            // over, a method's receiver) while code may run.
            None if self.frozen_root(base) => {
                let fty = self.cx.member_ty(bty, index);
                match number(self.cx.ty(fty)) {
                    true => BoxHold::No,
                    false => BoxHold::IfReplaceable,
                }
            }
            None => BoxHold::No,
        };
        let at = self.owner_write_down(write, base, bty);
        let v = self.field_base(base, |lw| lw.cx.member_ty(bty, index), hold);
        let bp = self.place_of(v, bty);
        if bp.proj.is_empty() && matches!(base.kind, hir::ExprKind::Call { .. }) {
            self.note_plain_tuple(bp.local, base, bty);
        }
        self.owner_write_barrier(at, &bp, bty);
        let p = self.field_place(&bp, bty, index);
        if mode == UseMode::Move && self.take_temp(&bp) {
            // Moving a field out of an owned temporary: the rest of it is dropped later.
            let fty = self.cx.member_ty(bty, index);
            self.own_rest(bp, bty, Rc::new(moved_field_pat(index, bty)));
            self.own_place(p.clone(), fty);
        } else if mode == UseMode::Move && self.in_temp(&p) {
            // Out of a part of one (`f().a.b`): the rest is dropped with the temporary.
            let fty = self.cx.member_ty(bty, index);
            let v = self.take_part(p, fty);
            return self.own_value(v, fty);
        }
        Operand::Copy(p)
    }

    /// Move field `index` out of the narrowed union member `base` of local `id`: the union value
    /// is consumed — the field is copied out, the rest of the member dropped now (sema treats the
    /// local as moved from here on).
    fn move_member_field(
        &mut self,
        base: &hir::Expr,
        bty: TyId,
        index: u32,
        id: LocalId,
    ) -> Operand {
        let v = self.expr(base);
        let bp = self.place_of(v, bty);
        let fty = self.cx.member_ty(bty, index);
        let fp = self.field_place(&bp, bty, index);
        let vt = self.cx.ty(fty);
        let out = self.copy_to_temp(Operand::Copy(fp), vt);
        self.drop_rest(bp, bty, &moved_field_pat(index, bty));
        self.mark_moved(id);
        Operand::Copy(Place::local(out))
    }

    /// Move the value at `p` (a part of a local that stays owned: `x.a.b`, the payload of a
    /// narrowed `x.f`, a field of a local with a drop flag) into a fresh temporary and leave the
    /// all-zero value behind, which drops as nothing: the local's own drop, which may run on any
    /// path later, then skips the moved part (sema forbids using it again until reassigned).
    /// Every byte is zeroed ([`zero_slot`](Self::zero_slot)): a union's payload left as it was
    /// would drop, as the union's first member, what the moved value owns (#4897).
    fn take_part(&mut self, p: Place, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        let out = self.copy_to_temp(Operand::Copy(p.clone()), vt);
        self.zero_slot(&p, vt);
        Operand::Copy(Place::local(out))
    }

    /// Is field `index` of `ty` a zero-sized `void` field (nothing to read)?
    pub(super) fn is_unit_field(&mut self, ty: TyId, index: u32) -> bool {
        let base = match self.cx.kind(ty) {
            TyKind::Shared(inner) => inner,
            _ => ty,
        };
        let field = match self.cx.kind(base) {
            TyKind::Adt(..) => self.cx.fields_of(base)[index as usize],
            TyKind::Tuple(es) => es[index as usize],
            _ => return false,
        };
        self.cx.is_unit(field)
    }

    /// The element `base[index]`. An array of `never` has none (`xs[0]` of a `never[]`): the
    /// read stops as one out of bounds, and an element a cast let in is no value of the type
    /// the read is used as, so it stops too.
    pub(super) fn index_expr(&mut self, base: &hir::Expr, index: &hir::Expr) -> Operand {
        let v = self.element(base, index);
        let bty = self.sub(base.ty);
        // (A shared body's placeholder stands for no `never`: that has no layout to share.)
        let never = !self.cx.mentions_ph(bty)
            && matches!(self.cx.kind(bty), TyKind::Array(e) if self.cx.is_never(e));
        if !never || self.dead() {
            return v;
        }
        self.panic_msg("TypeError: a value of type `never` was read");
        self.terminate(Terminator::Unreachable);
        unit()
    }

    fn element(&mut self, base: &hir::Expr, index: &hir::Expr) -> Operand {
        let bty = self.sub(base.ty);
        self.note_index_use(base, index, false);
        let mut pre_i = None;
        // A table's header is the inline value, also where arrays of its type are boxes.
        let arr = match self.table_read(base) {
            Some(table) => table,
            None => {
                let frozen = self.frozen_root(base);
                let hold = match self.proj_hold.take() {
                    Some(h) => h,
                    None if frozen => {
                        let elem = self.elem_ty(bty);
                        match number(self.cx.ty(elem)) {
                            true => BoxHold::No,
                            false => BoxHold::IfReplaceable,
                        }
                    }
                    None => BoxHold::No,
                };
                // An index that may write may give the handle's variable another handle itself.
                let hold = match frozen && self.may_write(index) {
                    true => BoxHold::Yes,
                    false => hold,
                };
                let v = self.index_base(base, index, hold, frozen);
                let arr = self.place_of(v, bty);
                if let Some(p) = self.view_index_elem(&arr, bty, index, None, Reach::Read, None) {
                    return Operand::Copy(p);
                }
                let (arr, i) = self.index_content(&arr, bty, index, None, Reach::Read);
                pre_i = i;
                arr
            }
        };
        let i = pre_i.unwrap_or_else(|| self.expr(index));
        let ity = self.vty(index.ty);
        if self.undefined_past_end(bty) {
            return Operand::Copy(self.elem_or_undefined(&arr, bty, i, ity));
        }
        if self.element_is_there(index) {
            let i = self.cast_to(i, ity, Ty::U64);
            let elem = self.elem_ty(bty);
            return Operand::Copy(self.elem_place(&arr, i, elem));
        }
        Operand::Copy(self.elem_place_checked(&arr, bty, i, ity))
    }

    /// Place of the payload of an option value at `p` (the value itself for null-niche options,
    /// and for flag-only options, whose zero-sized payload is never read).
    pub(super) fn some_payload(&mut self, p: &Place, opt: TyId) -> Place {
        match self.cx.ty(opt) {
            Ty::Ptr | Ty::Bool => p.clone(),
            _ => proj(p, Proj::Field(1)),
        }
    }

    /// The payload (of type `ty`) of the option `inner`. When `ty` is the option type itself
    /// (a generic `U | null` at a nullable `U`, `TyTable::intern`), that is the value itself.
    pub(super) fn unwrap_some(&mut self, inner: &hir::Expr, mode: UseMode, ty: TyId) -> Operand {
        let oty = self.sub(inner.ty);
        let pty = if self.sub(ty) == oty {
            oty
        } else {
            let TyKind::Option(pty, _) = self.cx.kind(oty) else {
                ice("unwrap of a non-option")
            };
            pty
        };
        if mode == UseMode::Move && self.through_counted(inner, oty) {
            let v = self.unwrap_some(inner, UseMode::Borrow, ty);
            let s = self.share_value(v, pty);
            return self.own_value(s, pty);
        }
        let v = self.expr(inner);
        let p = self.place_of(v, oty);
        let checked = self.check_narrowed_field(inner, &p, oty);
        if pty != oty && self.cx.is_unit(pty) {
            // A zero-sized payload (`"x"` of `"x" | null`) has nothing to read: the option's
            // flag is not the payload, and a store of it would write a `bool` into the
            // payload's place (a zero-sized field has none).
            return unit();
        }
        let payload = if pty == oty {
            p.clone()
        } else {
            self.some_payload(&p, oty)
        };
        let there = match checked {
            true => None,
            false => self.payload_there(&p, (pty, oty)),
        };
        let v =
            (self.move_payload(inner, &p, &payload, pty, mode)).unwrap_or(Operand::Copy(payload));
        // After the check the payload is a value: no view of `null` (and its slot) to make.
        if checked {
            return v;
        }
        let taken = self.takes_part(inner, mode);
        self.or_null_view(v, there, pty, taken)
    }

    /// A union member read of a field that a `typeof` test narrowed (an `UnwrapVariant` not
    /// rooted at a local): a call since the test may have changed the field, so its variant is
    /// checked again, as `check_narrowed_field` checks a narrowed nullable field.
    fn check_narrowed_variant(&mut self, inner: &hir::Expr, p: &Place, ety: TyId, at: VariantAt) {
        if at == VariantAt::Whole {
            return;
        }
        if self.dead() {
            return;
        }
        let member = self.variant_place(p, ety, at).1;
        self.test_member(p, ety, member);
        if unwrap_root(inner).is_some() {
            return;
        }
        // `undefined` passes as a primitive member (`member_or_falsy`): it stopped as any other.
        let after = self.when_undefined(p, ety, |_| {});
        let fail = self.new_block();
        self.test_variant_at(at, &[], p, ety, fail);
        let ok = self.new_block();
        self.goto(ok);
        self.switch_to(fail);
        let msg = self.narrowed_read_error(inner, "a value of another type");
        let a = self.panic_text(&msg);
        self.panic_call(a);
        self.switch_to(ok);
        self.unset_join(after);
    }

    /// [`Self::unwrap_variant`] of member `i` of the union `inner`, the payload of the option
    /// `base`, where that may be a view of a nothing (view_options.rs): a view of `null` at the
    /// member's type where the option has none.
    fn unwrap_some_variant(
        &mut self,
        base: &hir::Expr,
        inner: &hir::Expr,
        i: u32,
        mode: UseMode,
    ) -> Option<Operand> {
        let (oty, ety) = (self.sub(base.ty), self.sub(inner.ty));
        if oty == ety || !self.parts_hold_view(ety) {
            return None;
        }
        let v = self.expr(base);
        let p = self.place_of(v, oty);
        self.check_narrowed_field(base, &p, oty);
        let there = self.payload_there(&p, (ety, oty));
        let u = self.some_payload(&p, oty);
        self.check_narrowed_variant(inner, &u, ety, VariantAt::Index(i));
        let (payload, pty) = self.variant_part(&u, ety, i, 0);
        if self.dead() || self.cx.is_unit(pty) {
            return Some(unit());
        }
        let v =
            (self.move_payload(base, &p, &payload, pty, mode)).unwrap_or(Operand::Copy(payload));
        let taken = self.takes_part(base, mode);
        Some(self.or_null_view(v, there, pty, taken))
    }

    /// Does reading a payload out of `base` in `mode` move it out of a variable?
    fn takes_part(&self, base: &hir::Expr, mode: UseMode) -> bool {
        mode == UseMode::Move
            && part_root(base).is_some_and(|id| self.info[id.0 as usize].droppable)
    }

    /// Payload of the (flow-narrowed) union value `inner` known to be in `variant`.
    pub(super) fn unwrap_variant(
        &mut self,
        inner: &hir::Expr,
        variant: u32,
        mode: UseMode,
    ) -> Operand {
        let ety = self.sub(inner.ty);
        let at = self.variant_at(inner.ty, variant, ety);
        if mode == UseMode::Move && self.through_counted(inner, ety) {
            let v = self.unwrap_variant(inner, variant, UseMode::Borrow);
            let pty = self.variant_ty(ety, at);
            let s = self.share_value(v, pty);
            return self.own_value(s, pty);
        }
        if let (hir::ExprKind::UnwrapSome(base, _), VariantAt::Index(i)) = (&inner.kind, at) {
            if let Some(v) = self.unwrap_some_variant(base, inner, i, mode) {
                return v;
            }
        }
        let v = self.expr(inner);
        let p = self.place_of(v, ety);
        self.check_narrowed_variant(inner, &p, ety, at);
        let (payload, pty) = self.variant_place(&p, ety, at);
        if self.cx.is_unit(pty) {
            // A zero-sized payload (a literal member like `"mid"`) has no field to read.
            return unit();
        }
        let v = self
            .move_payload(inner, &p, &payload, pty, mode)
            .unwrap_or(Operand::Copy(payload));
        self.member_or_falsy(v, pty, &p, ety)
    }

    /// The payload of the variant at `at` of the union `ty` at `p`, and its type.
    fn variant_place(&mut self, p: &Place, ty: TyId, at: VariantAt) -> (Place, TyId) {
        match at {
            VariantAt::Index(i) => self.variant_part(p, ty, i, 0),
            // The union collapsed to this member: the value itself.
            VariantAt::Whole => (p.clone(), ty),
            VariantAt::Nothing | VariantAt::Never => (p.clone(), self.variant_ty(ty, at)),
            VariantAt::Present(i) => {
                let (payload, inner) = self.present_part(p, ty);
                self.variant_place(&payload, inner, VariantAt::in_payload(i))
            }
        }
    }

    /// The type of the payload of the variant at `at` of the union `ty`.
    fn variant_ty(&mut self, ty: TyId, at: VariantAt) -> TyId {
        match (at, self.cx.kind(ty)) {
            (VariantAt::Index(i), _) => self.cx.variant_tys(ty, i)[0],
            (VariantAt::Whole, _) => ty,
            (VariantAt::Nothing, _) => self.cx.intern(TyKind::Unit),
            (VariantAt::Never, _) => self.cx.intern(TyKind::Never),
            (VariantAt::Present(i), TyKind::Option(inner, _)) => {
                self.variant_ty(inner, VariantAt::in_payload(i))
            }
            (VariantAt::Present(_), _) => ice("the payload of a non-option type"),
        }
    }

    /// Moving the payload out of an option / union moves all it owns: a local the payload
    /// belongs to is moved as a whole; an owned temporary hands the payload on. Returns the
    /// payload's new home when it was taken out of a part of a local.
    fn move_payload(
        &mut self,
        inner: &hir::Expr,
        p: &Place,
        payload: &Place,
        pty: TyId,
        mode: UseMode,
    ) -> Option<Operand> {
        if mode != UseMode::Move {
            return None;
        }
        match unwrap_root(inner) {
            Some(id) => self.mark_moved(id),
            None if part_root(inner).is_some_and(|id| self.info[id.0 as usize].droppable) => {
                // The payload of an option / union inside a local (`x.f!`): it is copied out
                // and the whole option becomes null / the union its zero value, every byte of it
                // (`take_part`).
                let vt = self.cx.ty(pty);
                let out = self.copy_to_temp(Operand::Copy(payload.clone()), vt);
                let ot = self.vty(inner.ty);
                self.zero_slot(p, ot);
                return Some(Operand::Copy(Place::local(out)));
            }
            None => {
                if self.take_temp(p) {
                    self.own_place(payload.clone(), pty);
                } else if self.in_temp(p) {
                    // An option or union in a part of a temporary (`f().a!`), as one in a local.
                    let vt = self.cx.ty(pty);
                    let out = self.copy_to_temp(Operand::Copy(payload.clone()), vt);
                    let ot = self.vty(inner.ty);
                    self.zero_slot(p, ot);
                    return Some(self.own_value(Operand::Copy(Place::local(out)), pty));
                }
            }
        }
        None
    }

    /// Evaluate a place expression (assignment target).
    pub(super) fn place_expr(&mut self, e: &hir::Expr) -> Place {
        self.place_expr_with(e, &mut VecDeque::new())
    }

    /// Evaluate the root of place `e` when it is not a place, then its index expressions
    /// (outermost base first), into temporaries, so they run before an assignment's right-hand
    /// side as in JS (`xs[f()] = g()` calls `f` first) while the element places themselves are
    /// formed only after it (the right-hand side may grow the array).
    pub(super) fn place_indices(&mut self, e: &hir::Expr, out: &mut VecDeque<Operand>) {
        use hir::ExprKind as K;
        match &e.kind {
            // A view's (or a typed proxy's) field holding an object: read once, through the
            // trap, and written into (`proxy_field_root`).
            K::Field { .. } | K::UnwrapVariant { .. } if self.proxy_field_root(e) => {
                self.proxy_root_index(e, out)
            }
            K::Field { .. } if self.tuple_rest_array_indices(e, out) => {}
            K::Field { base, .. }
            | K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base) => self.place_indices(base, out),
            K::Index { base, index, .. } => {
                self.target_indices(base, index, out);
                let i = self.expr(index);
                out.push_back(self.freeze(i, index.ty));
            }
            K::Local(..) => {}
            K::Global(d) if self.slot_of(*d).is_some() || self.is_static_atomic(*d) => {}
            // A root that is not a place (`get().v = r()`, `m.get(k)!.v = r()`) is evaluated
            // once, before the right-hand side; every later forming of the place reuses it.
            _ => {
                let v = self.expr(e);
                out.push_back(self.freeze(v, e.ty));
            }
        }
    }

    /// `place_expr` with the root and index operands `pre` evaluated by `place_indices`.
    pub(super) fn place_expr_with(&mut self, e: &hir::Expr, pre: &mut VecDeque<Operand>) -> Place {
        let at = std::ptr::from_ref(e).addr();
        if let Some((_, held)) = self.pinned_base.take_if(|(base, _)| *base == at) {
            return held;
        }
        use hir::ExprKind as K;
        if let K::Field { base, index, .. } = &e.kind {
            if let Some(part) = self.fixed_part(base, *index) {
                let ty = self.sub(e.ty);
                let ty = self.cx.ty(ty);
                return self.operand_place(part, ty);
            }
        }
        match &e.kind {
            K::Local(id, _) => self
                .local_target(*id)
                .unwrap_or_else(|| ice("place of a Unit local")),
            K::Global(d) if self.slot_of(*d).is_some() => {
                let slot = self.slot_of(*d).unwrap_or_default();
                if let Some(f) = self.fixed_slot(*d, slot) {
                    let ty = self.sub(e.ty);
                    let ty = self.cx.ty(ty);
                    return self.operand_place(f, ty);
                }
                self.module_slot(slot)
            }
            K::Global(d) if self.is_static_atomic(*d) => self
                .static_atomic(*d)
                .unwrap_or_else(|| ice("static atomic")),
            K::Field { .. } | K::UnwrapVariant { .. } if self.proxy_field_root(e) => {
                self.proxy_root_place(e, pre)
            }
            K::Field { base, .. } if self.tuple_rest_part(base) => self.tuple_rest_place(e, pre),
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                self.cx.note_tuple_write(bty);
                // A read the place is formed through (a store's target isn't one): whether it
                // is tested, and its message, before the base's own use is recorded over it.
                let target = self.unset_exempt.take_if(|s| *s == e.span).is_some();
                let test = (!target && self.unset_read_tested(base, bty, *index))
                    .then(|| self.unset_message(base, bty, *index));
                self.note_member_use(base, bty, *index, target);
                let bp = self.place_expr_with(base, pre);
                let barrier = !self.captured_root(base);
                let fp = self.field_target(&bp, bty, *index, barrier, target);
                if let Some(msg) = test {
                    let fty = self.cx.member_ty(bty, *index);
                    self.test_unset(fp.clone(), fty, &msg);
                }
                self.weak_on_the_way(fp, bty, *index)
            }
            K::Index { base, index, .. } => {
                let bty = self.sub(base.ty);
                // A store's own target writes the element; one on the way to it reads it.
                let set = self.unset_exempt.take_if(|s| *s == e.span).is_some();
                let arr = self.index_target_base(base, index, pre, set);
                let mark = self.view_writes_mark();
                if !self.captured_root(base) {
                    self.target_barrier(&arr, bty);
                }
                let reach = match set {
                    true => Reach::Store(mark),
                    false => Reach::Through(mark),
                };
                self.index_target(&arr, bty, index, pre.pop_front(), reach, e.span)
            }
            K::UnwrapSome(inner, _) => {
                let oty = self.sub(inner.ty);
                let p = self.place_expr_with(inner, pre);
                self.check_narrowed_field(inner, &p, oty);
                let ety = self.sub(e.ty);
                self.unwrapped_place(p, oty, ety)
            }
            K::UnwrapVariant { expr, variant, .. } => {
                let ety = self.sub(expr.ty);
                let p = self.place_expr_with(expr, pre);
                let at = self.variant_at(expr.ty, *variant, ety);
                self.check_narrowed_variant(expr, &p, ety, at);
                let (payload, pty) = self.variant_place(&p, ety, at);
                match self.member_or_falsy(Operand::Copy(payload), pty, &p, ety) {
                    Operand::Copy(at) => at,
                    _ => ice("a member read is a place"),
                }
            }
            K::Downcast(inner) => {
                self.note_narrowed(inner.ty, e.ty);
                let p = self.place_expr_with(inner, pre);
                self.downcast_place(p, (inner.ty, e.ty))
            }
            _ => {
                let v = match pre.pop_front() {
                    Some(v) => v,
                    None => self.expr(e),
                };
                let ty = self.sub(e.ty);
                self.place_of(v, ty)
            }
        }
    }
}

/// Pattern "field `index` was moved out" used to drop the rest of an owned temporary.
fn moved_field_pat(index: u32, ty: TyId) -> Pat {
    let moved = Pat {
        kind: PatKind::Binding(LocalId(u32::MAX), UseMode::Move),
        ty,
        span: velt_common::Span::DUMMY,
    };
    Pat {
        kind: PatKind::Adt {
            fields: vec![(index, moved)],
        },
        ty,
        span: velt_common::Span::DUMMY,
    }
}

/// The local a union member read (an `UnwrapSome` / `UnwrapVariant` chain containing an
/// `UnwrapVariant`) is rooted at.
impl FnLower<'_, '_> {
    /// Is place `e` a part of a module-level `let` (which the module state keeps owning)?
    fn in_module_state(&self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Global(d) => self.slot_of(*d).is_some(),
            K::Field { base, .. }
            | K::Index { base, .. }
            | K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base) => self.in_module_state(base),
            _ => false,
        }
    }
}

pub(super) fn member_root(e: &hir::Expr) -> Option<LocalId> {
    match &e.kind {
        hir::ExprKind::UnwrapVariant { expr, .. } => unwrap_root(expr),
        hir::ExprKind::UnwrapSome(base, _) | hir::ExprKind::Downcast(base) => member_root(base),
        _ => None,
    }
}

/// The local an option / union payload projection chain (`UnwrapSome` / `UnwrapVariant`) is
/// rooted at.
pub(super) fn unwrap_root(e: &hir::Expr) -> Option<LocalId> {
    match &e.kind {
        hir::ExprKind::Local(id, _) => Some(*id),
        hir::ExprKind::UnwrapSome(base, _)
        | hir::ExprKind::UnwrapVariant { expr: base, .. }
        | hir::ExprKind::Downcast(base) => unwrap_root(base),
        _ => None,
    }
}

/// The local a chain of field / payload projections (`x`, `x.a.b`, `x.f!`) is rooted at.
pub(super) fn part_root(e: &hir::Expr) -> Option<LocalId> {
    match &e.kind {
        hir::ExprKind::Local(id, _) => Some(*id),
        hir::ExprKind::Field { base, .. }
        | hir::ExprKind::UnwrapSome(base, _)
        | hir::ExprKind::UnwrapVariant { expr: base, .. }
        | hir::ExprKind::Downcast(base) => part_root(base),
        _ => None,
    }
}

/// Is a value of VIR type `t` a number (or bool), which a read copies out whole? A pointer (a
/// counted object, a class object) still points into what it was read from.
pub(super) fn number(t: Ty) -> bool {
    t.is_scalar() && t != Ty::Ptr
}
