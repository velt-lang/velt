//! Assignment to a place (a variable, a field, an element, an option or union payload): the
//! target's indices first, then the new value; the old value dropped, the new one stored
//! (place.rs makes the places; compound_assign.rs the compound forms).

use std::collections::VecDeque;

use velt_sema::hir::{self, LocalId, TyId, TyKind};

use super::array_view::ViewSync;
use super::array_view_index::Reach;
use super::operand::proj;
use super::{cint, unit, FnLower};
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `place = value`: evaluate the target's indices, then the new value; drop the old, store.
    pub(super) fn assign_expr(&mut self, place: &hir::Expr, value: &hir::Expr) -> Operand {
        if let hir::ExprKind::Local(l, _) = place.kind {
            self.note_replaced(l);
        }
        self.note_object_write(place);
        if let Some((d, c)) = self.c_global_of(place) {
            return self.c_global_assign(d, &c, value);
        }
        if let Some((field, v)) = self.spread_update(place, value) {
            return self.assign_expr(&field, v);
        }
        if let hir::ExprKind::Field { base, index, .. } = &place.kind {
            let bty = self.sub(base.ty);
            if self.cx.trapped_field(bty, *index) {
                if !self.is_unit_field(bty, *index) {
                    return self.proxy_assign(place, base, *index, value);
                }
                let fty = self.cx.member_ty(bty, *index);
                if let TyKind::Literal(_) = self.cx.kind(fty) {
                    return self.proxy_assign_literal((base, bty, *index), value);
                }
            }
            if let Some(done) = self.weak_assign((base, bty, *index), value) {
                return done;
            }
        }
        if let Some(done) = self.cursor_assign(place, value) {
            return done;
        }
        if let Some(done) = self.weak_local_assign(place, value) {
            return done;
        }
        self.note_replaced_owner(place, value);
        if let Some(done) = self.str_append(place, value) {
            return done;
        }
        let (mut pre, held) = (VecDeque::new(), self.held_targets.len());
        self.assign_target_indices(place, value, &mut pre);
        let pin = match place.kind {
            hir::ExprKind::Local(..) => None,
            _ => {
                let later = self.later_of(value);
                self.pin_target(place, &pre, (&[value], later))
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
            self.raw_part_replaced(*id);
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
        let p = self.place_after(pin.as_ref(), place, &mut pre);
        self.held_targets.truncate(held);
        let v = match self.cx.tracked(ty) {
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

    /// `xs[i] = v` on an array where `i` may be its length: an append there, as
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
            || self.captured_root(place)
            || self.cx.ty(ty) == Ty::Unit
        {
            return None;
        }
        let arr = self.index_target_base(base, index, pre, true);
        let mark = self.view_writes_mark();
        if !self.captured_root(base) {
            self.target_barrier(&arr, bty);
        }
        let i = match pre.pop_front() {
            Some(i) => i,
            None => self.expr(index),
        };
        let v = match self.cx.tracked(ty) {
            true => self.detach(v, place.ty),
            false => v,
        };
        let ity = self.vty(index.ty);
        let (append, done) = (self.new_block(), self.new_block());
        let prev = self.enter_span(place.span);
        let at = (Some(i.clone()), Reach::Store(mark), Some(append));
        let iu = i.clone();
        let (hdr, p) = match self.view_index_elem(&arr, bty, index, at.0, at.1, at.2) {
            Some(p) => (None, p),
            None => {
                // The header itself, for an array boxed in a counted object of its own.
                let hdr = self.content(&arr, bty);
                let p = self.elem_place_checked_or(&hdr, bty, i, ity, Some(append));
                (Some(hdr), p)
            }
        };
        self.restore_loc(prev);
        let drops = self.cx.needs_drop(ty);
        let elem = self.elem_ty(bty);
        // A string for a view type: the append adds an empty one, whose place the store then goes
        // to, so that the value has one use. With another on the append's path LLVM moves it into
        // the element word by word (5% of a loop that copies strings). A constant is moved so
        // anyway, and is better stored on each path.
        let moved = matches!(self.cx.kind(elem), TyKind::Str) && !constant_text(value);
        let slot = match hdr.is_none() && moved {
            true => Some(Place::local(p.local)),
            false => {
                self.store_assigned_absent(value, place, p.clone(), v.clone(), ty, shared, drops);
                None
            }
        };
        self.goto(done);
        self.switch_to(append);
        // A view appends to its mirror, brought to the original's length first (as a `push`);
        // the element goes back to the original after the assignment (`view_write_at`).
        let hdr = match hdr {
            Some(hdr) => hdr,
            None => {
                // Retained before the branch (`view_index_elem`), where a hop is.
                let hops = std::mem::replace(&mut self.retain_hops, false);
                let mirror = self.content_with(&arr, bty, ViewSync::Len);
                self.retain_hops = hops;
                mirror
            }
        };
        // The append is one call of an out-of-line, rare helper: the loops that store elements
        // keep their size and their facts (a call that writes only that array's header).
        let a = self.addr(hdr.clone());
        let f = self.cx.func(super::work::Work::ArrayAppend(bty));
        // An aggregate element goes through a slot of this path's own (`build_array_append`).
        let vt = self.cx.ty(elem);
        if let Some(ep) = slot {
            let empty = Place::local(self.temp(vt));
            for k in 0..3 {
                let zero = Rvalue::Use(cint(0, Ty::U64));
                self.assign(proj(&empty, Proj::Field(k)), zero);
            }
            let e = self.addr(empty);
            self.call(crate::vir::Callee::Func(f), vec![a, e], None, false);
            let iu = self.view_index(iu, ity);
            let new = self.elem_place(&hdr, iu, elem);
            let new = self.addr(new);
            self.assign(ep, Rvalue::Use(new));
            self.goto(done);
            self.switch_to(done);
            self.store_assigned_absent(value, place, p, v, ty, shared, drops);
            return Some(unit());
        }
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
        let flag = self.written_place(place, &p);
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
        if !self.tracked(ty) {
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

/// Is `e` a string literal, or one of several (`c ? "a" : "b"`)?
fn constant_text(e: &hir::Expr) -> bool {
    match &e.kind {
        hir::ExprKind::Lit(hir::Lit::Str(_)) => true,
        hir::ExprKind::If { then, els, .. } => constant_text(then) && constant_text(els),
        _ => false,
    }
}
