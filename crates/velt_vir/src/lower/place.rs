//! Place expressions: field access (struct fields inline, class fields through the object
//! pointer, `shared<T>` through its box), array indexing, option payloads, and assignment /
//! compound assignment to any of them (dropping the old value).

use std::collections::VecDeque;
use std::rc::Rc;

use velt_sema::hir::{self, LocalId, Pat, PatKind, TyId, TyKind, UseMode};

use super::async_fn::BoxHold;
use super::operand::proj;
use super::types::VariantAt;
use super::{ice, unit, FnLower};
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Place of field `index` of a value of concrete type `ty` stored at `base`.
    pub(super) fn field_place(&mut self, base: &Place, ty: TyId, index: u32) -> Place {
        match self.cx.kind(ty) {
            TyKind::Adt(..) if self.cx.is_class(ty) => {
                let obj = self.cx.obj_agg(ty);
                if self.cx.proxiable(ty) {
                    self.proxy_guard(base);
                }
                let base = self.retained_hop(base, ty);
                let p = proj(&base, Proj::Deref(Ty::Agg(obj)));
                proj(&p, Proj::Field(self.cx.vir_field(ty, index)))
            }
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                if self.cx.proxiable(ty) {
                    self.proxy_guard(base);
                }
                let value = self.field_content(base, ty, index);
                proj(&value, Proj::Field(self.cx.vir_field(ty, index)))
            }
            TyKind::Shared(inner) => {
                let bx = self.cx.shared_box(inner);
                let p = proj(base, Proj::Deref(Ty::Agg(bx)));
                let v = proj(&p, Proj::Field(1));
                self.field_place(&v, inner, index)
            }
            k => ice(format_args!("field access on {k:?}")),
        }
    }

    /// `base.index` as a value, its slot not tested (`unset_reads.rs` `field_expr` tests it).
    pub(super) fn field_expr_untested(
        &mut self,
        base: &hir::Expr,
        index: u32,
        mode: UseMode,
    ) -> Operand {
        let bty = self.sub(base.ty);
        let write = std::mem::take(&mut self.owner_write);
        if self.cx.proxiable(bty) {
            return match self.is_unit_field(bty, index) {
                true => self.proxy_unit_field_read(base, bty, index),
                false => self.proxy_field_read(base, bty, index, mode),
            };
        }
        if let Some(v) = self.weak_field_expr(base, bty, index) {
            return v;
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
        let v = self.projection_base(base, hold);
        let bp = self.place_of(v, bty);
        self.owner_write_barrier(at, &bp, bty);
        let p = self.field_place(&bp, bty, index);
        if mode == UseMode::Move && self.take_temp(&bp) {
            // Moving a field out of an owned temporary: the rest of it is dropped later.
            let fty = self.cx.member_ty(bty, index);
            self.own_rest(bp, bty, Rc::new(moved_field_pat(index, bty)));
            self.own_place(p.clone(), fty);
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
            TyKind::Adt(..) => self.cx.adt_field_tys(base)[index as usize],
            TyKind::Tuple(es) => es[index as usize],
            _ => return false,
        };
        self.cx.is_unit(field)
    }

    pub(super) fn index_expr(&mut self, base: &hir::Expr, index: &hir::Expr) -> Operand {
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
                if let Some(p) = self.view_index_elem(&arr, bty, index, None, None) {
                    return Operand::Copy(p);
                }
                let (arr, i) = self.index_content(&arr, bty, index, None, None);
                pre_i = i;
                arr
            }
        };
        let i = pre_i.unwrap_or_else(|| self.expr(index));
        let ity = self.vty(index.ty);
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
        self.check_narrowed_field(inner, &p, oty);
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
        let v =
            (self.move_payload(inner, &p, &payload, pty, mode)).unwrap_or(Operand::Copy(payload));
        self.unwrapped_view(v, pty, oty)
    }

    /// Sema unwraps a narrowed local directly (nothing can change it unseen) and a narrowed
    /// field path (`node.left` after `node.left !== null`) through this check: a call since
    /// the test may have set the field to null, which panics here instead of reading `null`.
    fn check_narrowed_field(&mut self, inner: &hir::Expr, p: &Place, oty: TyId) {
        if matches!(inner.kind, hir::ExprKind::Local(..)) || self.dead() {
            return;
        }
        let some = self.option_is_some(p, oty);
        let (ok, null) = (self.new_block(), self.new_block());
        self.branch(some, ok, null);
        self.switch_to(null);
        // The nothing the field's type has (`undefined` for an optional field).
        let word = match self.cx.kind(oty) {
            TyKind::Option(_, n) => n.word(),
            _ => "null",
        };
        let msg = self.narrowed_read_error(inner, word);
        let a = self.panic_text(&msg);
        self.panic_call(a);
        self.switch_to(ok);
    }

    /// A union member read of a field that a `typeof` test narrowed (an `UnwrapVariant` not
    /// rooted at a local): a call since the test may have changed the field, so its variant is
    /// checked again, as `check_narrowed_field` checks a narrowed nullable field.
    fn check_narrowed_variant(&mut self, inner: &hir::Expr, p: &Place, ety: TyId, at: VariantAt) {
        let VariantAt::Index(i) = at else {
            return;
        };
        if unwrap_root(inner).is_some() || self.dead() {
            return;
        }
        let fail = self.new_block();
        self.test_variant(i, &[], p, ety, fail);
        let ok = self.new_block();
        self.goto(ok);
        self.switch_to(fail);
        let msg = self.narrowed_read_error(inner, "a value of another type");
        let a = self.panic_text(&msg);
        self.panic_call(a);
        self.switch_to(ok);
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
            let pty = match at {
                VariantAt::Index(i) => self.cx.variant_tys(ety, i)[0],
                VariantAt::Whole => ety,
            };
            let s = self.share_value(v, pty);
            return self.own_value(s, pty);
        }
        let v = self.expr(inner);
        let p = self.place_of(v, ety);
        self.check_narrowed_variant(inner, &p, ety, at);
        let (payload, pty) = match at {
            VariantAt::Index(i) => self.variant_part(&p, ety, i, 0),
            // The union collapsed to this member: the value itself.
            VariantAt::Whole => (p.clone(), ety),
        };
        if self.cx.is_unit(pty) {
            // A zero-sized payload (a literal member like `"mid"`) has no field to read.
            return unit();
        }
        self.move_payload(inner, &p, &payload, pty, mode)
            .unwrap_or(Operand::Copy(payload))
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
            K::Field { .. } if self.proxy_field_root(e) => self.proxy_root_index(e, out),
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
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(id, _) => self
                .local_target(*id)
                .unwrap_or_else(|| ice("place of a Unit local")),
            K::Global(d) if self.slot_of(*d).is_some() => {
                let slot = self.slot_of(*d).unwrap_or_default();
                self.module_slot(slot)
            }
            K::Global(d) if self.is_static_atomic(*d) => self
                .static_atomic(*d)
                .unwrap_or_else(|| ice("static atomic")),
            K::Field { .. } if self.proxy_field_root(e) => self.proxy_root_place(e, pre),
            K::Field { base, .. } if self.tuple_rest_union(base).is_some() => {
                self.tuple_rest_union_place(e, pre)
            }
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
                if !self.captured_root(base) {
                    self.field_target_barrier(&bp, bty, *index);
                }
                let fp = self.field_place(&bp, bty, *index);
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
                self.index_target(&arr, bty, index, pre.pop_front(), mark, e.span)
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
                match at {
                    VariantAt::Index(i) => self.variant_part(&p, ety, i, 0).0,
                    VariantAt::Whole => p,
                }
            }
            K::Downcast(inner) => {
                let p = self.place_expr_with(inner, pre);
                self.downcast_place(p, inner.ty)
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

    /// `place = value`: evaluate the target's indices, then the new value; drop the old, store.
    pub(super) fn assign_expr(&mut self, place: &hir::Expr, value: &hir::Expr) -> Operand {
        self.note_object_write(place);
        if let Some((d, c)) = self.c_global_of(place) {
            return self.c_global_assign(d, &c, value);
        }
        if let Some((field, v)) = self.spread_update(place, value) {
            return self.assign_expr(&field, v);
        }
        if let hir::ExprKind::Field { base, index, .. } = &place.kind {
            let bty = self.sub(base.ty);
            if self.cx.proxiable(bty) && !self.is_unit_field(bty, *index) {
                return self.proxy_assign(place, base, *index, value);
            }
            if let Some(done) = self.weak_assign((base, bty, *index), value) {
                return done;
            }
        }
        if let hir::ExprKind::Local(id, _) = place.kind {
            if let Some(bare) = self.info[id.0 as usize].cursor {
                self.cursor_store(id, value, bare, true);
                return unit();
            }
        }
        if let Some(done) = self.weak_local_assign(place, value) {
            return done;
        }
        if let Some(done) = self.str_append(place, value) {
            return done;
        }
        let (mut pre, held) = (VecDeque::new(), self.held_targets.len());
        self.assign_target_indices(place, value, &mut pre);
        let pin = match place.kind {
            hir::ExprKind::Local(..) => None,
            _ => {
                let later = self.later_of(value);
                self.pin_target(place, &pre, later)
            }
        };
        // Into the caller's container in a `read` callback: counted as the caller counts.
        let v = match self.captured_root(place) {
            true => self.keep_stored(value),
            false => self.consume(value),
        };
        if self.dead() {
            self.held_targets.truncate(held);
            return unit();
        }
        if let hir::ExprKind::Local(id, _) = &place.kind {
            if let Some(p) = self.local_target(*id) {
                let v = self.detach(v, place.ty);
                self.drop_old(*id, &v);
                self.store(p, v);
                self.mark_init(*id);
            }
            return unit();
        }
        let refill = self.refilled_field(place);
        let ty = self.sub(place.ty);
        let shared = self.through_counted(place, ty);
        if pin.is_none() && refill.is_none() {
            let at = (v.clone(), ty, shared);
            if let Some(done) = self.assign_at_length(place, value, &mut pre, at) {
                self.held_targets.truncate(held);
                return done;
            }
        }
        self.unset_exempt = Some(place.span);
        let p = self.place_expr_with(place, &mut pre);
        self.held_targets.truncate(held);
        let v = match self.cx.needs_drop(ty) {
            true => self.detach(v, place.ty),
            false => v,
        };
        let drops = refill.is_none() && self.cx.needs_drop(ty);
        let unstored = v.clone();
        self.write_pinned(
            pin,
            p,
            |this, p| this.store_assigned_absent(value, place, p, v, ty, shared, drops),
            |this| this.drop_unstored(&unstored, ty),
        );
        unit()
    }

    /// `xs[i] = v` on an array (not a view) where `i` may be its length: an append there, as
    /// JavaScript grows the array by one (#1526); any other index is the checked store of an
    /// element, which panics past the end. `None` (nothing emitted) for any other target, and
    /// in std code, which never writes at the length (that panicked) and whose loops would pay
    /// for the path (a 5% base64 row). The array and the index are formed as `place_expr_with`
    /// forms them, after `v`; `shared` (the array is reached through a counted object) goes to
    /// the element's store as there.
    fn assign_at_length(
        &mut self,
        place: &hir::Expr,
        value: &hir::Expr,
        pre: &mut VecDeque<Operand>,
        (v, ty, shared): (Operand, TyId, bool),
    ) -> Option<Operand> {
        let hir::ExprKind::Index { base, index, .. } = &place.kind else {
            return None;
        };
        let bty = self.sub(base.ty);
        if !self.user_body
            || !matches!(self.cx.kind(bty), TyKind::Array(_))
            || self.cx.array_view(bty)
            || self.captured_root(place)
            || self.cx.ty(ty) == Ty::Unit
        {
            return None;
        }
        let arr = self.index_target_base(base, index, pre, true);
        if !self.captured_root(base) {
            self.target_barrier(&arr, bty);
        }
        let i = match pre.pop_front() {
            Some(i) => i,
            None => self.expr(index),
        };
        let v = match self.cx.needs_drop(ty) {
            true => self.detach(v, place.ty),
            false => v,
        };
        let ity = self.vty(index.ty);
        // The header itself, for an array boxed in a counted object of its own.
        let hdr = self.content(&arr, bty);
        let (append, done) = (self.new_block(), self.new_block());
        let prev = self.enter_span(place.span);
        let p = self.elem_place_checked_or(&hdr, bty, i, ity, Some(append));
        self.restore_loc(prev);
        let drops = self.cx.needs_drop(ty);
        self.store_assigned_absent(value, place, p, v.clone(), ty, shared, drops);
        self.goto(done);
        self.switch_to(append);
        // The append is one call of an out-of-line, rare helper: the loops that store elements
        // keep their size and their facts (a call that writes only that array's header).
        let a = self.addr(hdr);
        let f = self.cx.func(super::work::Work::ArrayAppend(bty));
        // An aggregate element goes through a slot of this path's own (`build_array_append`).
        let elem = self.elem_ty(bty);
        let vt = self.cx.ty(elem);
        let v = match vt {
            Ty::Agg(_) => {
                let slot = self.copy_to_temp(v, vt);
                self.addr(Place::local(slot))
            }
            _ => v,
        };
        self.call(crate::vir::Callee::Func(f), vec![a, v], None, false);
        self.goto(done);
        self.switch_to(done);
        Some(unit())
    }

    /// The store of `place = v` into `p`, dropping the old value when `drops`.
    pub(super) fn store_assigned(
        &mut self,
        place: &hir::Expr,
        p: Place,
        v: Operand,
        ty: TyId,
        shared: bool,
        drops: bool,
    ) {
        let flag = self.presence_place(place, &p);
        // In read mode, the caller's container (rooted in what the `read` callback captured,
        // frozen.rs `captured_root`) holds no store object (`keep_for_caller` counted or copied
        // what is stored), and the old value, which the caller made, is released by the counts
        // outside read mode and freed after the reads (`LkMode::Deferred`: the reader may
        // still point at it uncounted).
        let mode = self.mode;
        let outside = match &place.kind {
            hir::ExprKind::Field { .. } | hir::ExprKind::Index { .. } => self.captured_root(place),
            _ => false,
        };
        if mode != super::LkMode::Plain && outside {
            self.mode = super::LkMode::Deferred;
        }
        let undefined = drops && self.starts_undefined(place);
        let order = self.order_before_assign(place, &p);
        self.store_assigned_in(flag, p, v, ty, shared, (drops, undefined));
        self.order_written(order);
        self.mode = mode;
    }

    fn store_assigned_in(
        &mut self,
        flag: Option<Place>,
        p: Place,
        v: Operand,
        ty: TyId,
        shared: bool,
        (drops, undefined): (bool, bool),
    ) {
        if shared && drops {
            // Other owners see the place: store first, then drop the old value (its `dispose`
            // may reach the place's container and must find it consistent).
            let vt = self.cx.ty(ty);
            let old = self.copy_to_temp(Operand::Copy(p.clone()), vt);
            self.store(p, v);
            match undefined {
                true => self.drop_unless_undefined(Place::local(old), ty),
                false => self.drop_glue(Place::local(old), ty),
            }
        } else if drops {
            match undefined {
                true => self.drop_unless_undefined(p.clone(), ty),
                false => self.drop_glue(p.clone(), ty),
            }
            self.store(p, v);
        } else {
            self.store(p, v);
        }
        // A write to a `presence` field makes it present.
        if let Some(fp) = flag {
            self.assign(fp, Rvalue::Use(FnLower::ctrue()));
        }
    }

    /// Assigning a field that was moved out of a local re-initializes it (nothing to drop).
    fn refilled_field(&mut self, place: &hir::Expr) -> Option<(LocalId, u32)> {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let hir::ExprKind::Local(id, _) = &base.kind else {
            return None;
        };
        let moved = &mut self.info[id.0 as usize].moved_fields;
        let pos = moved.iter().position(|f| f == index)?;
        moved.remove(pos);
        Some((*id, *index))
    }

    /// Before the old value of a droppable place is dropped, copy a new value that is still a
    /// reference into memory (e.g. a field moved out of the old value) into its own temporary.
    pub(super) fn detach(&mut self, v: Operand, ty: TyId) -> Operand {
        if !self.needs_drop(ty) {
            return v;
        }
        match v {
            Operand::Copy(p) if !p.proj.is_empty() => {
                let vt = self.vty(ty);
                Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(p), vt)))
            }
            v => v,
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
