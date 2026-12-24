//! Upcasts and views that copy: an object seen as a type with some of its fields, a function
//! value seen as another function type.

use velt_sema::hir::{self, TyId};

use super::FnLower;

impl FnLower<'_, '_> {
    /// Is `e` an `Upcast` that copies an object type's fields into a new object of the
    /// target type (`part_copy`): a fresh owned temporary, not a place rooted in its operand?
    pub(super) fn part_copy_upcast(&mut self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Upcast(inner) = &e.kind else {
            return false;
        };
        let (from, to) = (self.sub(inner.ty), self.sub(e.ty));
        self.part_copy(from, to) || self.callable_copy(from, to)
    }

    /// Is the `Upcast` of a `from` to a `to` a function with properties seen as one whose call
    /// can't be made (`callable_retyped`) that is built as a new value? Both types are counted
    /// boxes once the program has been lowered with the view (it notes both as shared, so the
    /// next pass boxes them): then the view is the same box, the one object, as sema promises
    /// (`===` holds, property writes are shared). Until then the value is built from the same
    /// fields.
    pub(super) fn callable_copy(&mut self, from: TyId, to: TyId) -> bool {
        if !self.callable_retyped(from, to) {
            return false;
        }
        // Counted boxes, whatever else the program does with either type: a box is the
        // object's identity, which `===` compares (an identity fact boxes a type that is only
        // copied, `note_identity`).
        self.cx.note_share(from);
        self.cx.note_share(to);
        self.cx.note_identity(from);
        self.cx.note_identity(to);
        !(self.cx.boxed(from) && self.cx.boxed(to))
    }

    /// Is the `Upcast` of a `from` to a `to` a function with properties seen as one whose call
    /// can't be made (sema's `never_call`): two callable object types of one layout, the same
    /// fields in order, of different defs? Its value is built as a `to` from the same fields.
    pub(super) fn callable_retyped(&mut self, from: TyId, to: TyId) -> bool {
        let (hir::TyKind::Adt(a, _), hir::TyKind::Adt(b, _)) =
            (self.cx.kind(from), self.cx.kind(to))
        else {
            return false;
        };
        if a == b {
            return false;
        }
        let (hir::Def::Adt(da), hir::Def::Adt(db)) = (self.cx.hir.def(a), self.cx.hir.def(b))
        else {
            return false;
        };
        let call = |d: &hir::AdtDef| d.fields.first().is_some_and(|f| f.name == "#call");
        let same_names = call(da)
            && call(db)
            && da.fields.len() == db.fields.len()
            && da
                .fields
                .iter()
                .zip(&db.fields)
                .all(|(f, g)| f.name == g.name);
        // Only a view: the target's call takes only `never` (sema's `never_call`).
        same_names && self.call_takes_only_never(to)
    }

    /// Does callable object type `t`'s call (its first field, a function type) take only
    /// `never`?
    fn call_takes_only_never(&mut self, t: TyId) -> bool {
        let Some(&f) = self.cx.adt_field_tys(t).first() else {
            return false;
        };
        match self.cx.kind(f).clone() {
            hir::TyKind::FnPtr { params, .. } => {
                !params.is_empty()
                    && params
                        .iter()
                        .all(|&p| matches!(self.cx.kind(p), hir::TyKind::Never))
            }
            _ => false,
        }
    }

    /// Is the `Upcast` of a `from` to a `to` a copy of some of `from`'s fields (both object
    /// types, `to` with fewer fields; sema accepted it as such, `generic_spread::part_copy`)?
    /// Two forms of one layout are the same value.
    pub(super) fn part_copy(&mut self, from: TyId, to: TyId) -> bool {
        let (hir::TyKind::Adt(a, _), hir::TyKind::Adt(b, _)) =
            (self.cx.kind(from), self.cx.kind(to))
        else {
            return false;
        };
        if a == b || self.cx.is_class(from) || self.cx.is_class(to) {
            return false;
        }
        let (hir::Def::Adt(da), hir::Def::Adt(db)) = (self.cx.hir.def(a), self.cx.hir.def(b))
        else {
            return false;
        };
        if da.fields.len() <= db.fields.len() {
            return false;
        }
        db.fields
            .iter()
            .all(|f| da.fields.iter().any(|g| g.name == f.name))
    }
}
