//! `delete o.a` of an optional field (sema `body::expr::delete_optional`): an assignment of
//! `Intrinsic::FieldAbsent`, which leaves a `presence` field absent: its value the option's
//! nothing and its flag clear, where any other write sets the flag (`store_assigned_in`).

use velt_sema::hir::{self, TyId};

use super::FnLower;
use crate::vir::{Const, Operand, Place, Proj, Rvalue, Ty};

/// Is `value` `Intrinsic::FieldAbsent`?
pub(super) fn is_field_absent(value: &hir::Expr) -> bool {
    matches!(
        &value.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldAbsent),
            ..
        }
    )
}

impl FnLower<'_, '_> {
    /// Records what writing the absent field `e` of a literal does (`consume`: another reference to
    /// its nothing), without its code: which types a program counts, and so how its objects are
    /// laid out, doesn't depend on how many fields its literals leave out.
    pub(super) fn note_absent(&mut self, e: &hir::Expr) {
        if self.tracked(e.ty) {
            let ty = self.sub(e.ty);
            self.cx.note_share(ty);
            self.cx.note_tuple_copy(ty);
        }
    }

    /// `store_assigned` of `value`, then for `Intrinsic::FieldAbsent` the field's presence flag
    /// cleared.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn store_assigned_absent(
        &mut self,
        value: &hir::Expr,
        place: &hir::Expr,
        p: Place,
        v: Operand,
        ty: TyId,
        shared: bool,
        drops: bool,
    ) {
        let absent = is_field_absent(value).then(|| p.clone());
        self.store_assigned(place, p, v, ty, shared, drops);
        if let Some(p) = absent {
            self.field_deleted(place, &p);
        }
    }

    /// After the store of `Intrinsic::FieldAbsent` into the HIR `place` (at VIR place `p`): the
    /// field is no key of its object any more.
    pub(super) fn field_deleted(&mut self, place: &hir::Expr, p: &Place) {
        if let Some(fp) = self.presence_place(place, p) {
            self.assign(
                fp,
                Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
            );
        }
        // A class's declared field: its rank goes (class_order.rs).
        if let hir::ExprKind::Field { base, index, .. } = &place.kind {
            let bt = self.sub(base.ty);
            if self.cx.is_class(bt) {
                self.class_order_deleted(p, bt, *index);
            }
            let mut object = p.clone();
            object.proj.pop();
            if self.cx.ty(bt) == Ty::Ptr && matches!(object.proj.last(), Some(Proj::Deref(_))) {
                object.proj.pop();
            }
            self.extras_forget(&object, bt, *index);
        }
    }

    /// Whether field `f` is present where a proxy tells: of a spread's source as it was read, and
    /// of an object that may be a proxy by its `has` trap. `None`: by its flag.
    pub(super) fn proxy_has_field(&mut self, f: &hir::Expr) -> Option<Operand> {
        let hir::ExprKind::Field { base, index, .. } = &f.kind else {
            return None;
        };
        let bt = self.sub(base.ty);
        if let Some(gives) = self.source_gives(base, *index) {
            return Some(gives);
        }
        let proxy = self.cx.proxiable(bt) && !self.is_spread_source(base);
        let proxy = proxy && !self.is_new_this(base);
        proxy.then(|| self.proxy_field_present(base, bt, *index))
    }

    /// The flag a store to the HIR `place` (at VIR place `p`) sets (`Cx::written_slot`).
    pub(super) fn written_place(&mut self, place: &hir::Expr, p: &Place) -> Option<Place> {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let bt = self.sub(base.ty);
        let slot = self.cx.written_slot(bt, *index)?;
        let mut fp = p.clone();
        match fp.proj.last_mut() {
            Some(Proj::Field(f)) => *f = slot,
            _ => super::ice("a flag of a field place without a field projection"),
        }
        Some(fp)
    }

    /// Sets the flag of the HIR `place` after a store at `p`, if it has one.
    pub(super) fn mark_written(&mut self, place: &hir::Expr, p: &Place) {
        if let Some(fp) = self.written_place(place, p) {
            self.assign(fp, Rvalue::Use(FnLower::ctrue()));
        }
    }

    /// The presence flag of the `presence` field the HIR `place` (at VIR place `p`) names.
    pub(super) fn presence_place(&mut self, place: &hir::Expr, p: &Place) -> Option<Place> {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let bt = self.sub(base.ty);
        let slot = self.cx.presence_slot(bt, *index)?;
        let mut fp = p.clone();
        match fp.proj.last_mut() {
            Some(Proj::Field(f)) => *f = slot,
            _ => super::ice("presence of a field place without a field projection"),
        }
        Some(fp)
    }
}
