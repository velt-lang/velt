//! An existing tuple where a tuple of other element types is expected (#3055): TypeScript
//! passes the one array, so Velt makes it a view of that tuple (velt_vir lower/tuple_view.rs),
//! written as the conversion through `any` that a view comes from: `AnyTo(U, t as any)`, as for
//! arrays (array_view_cast.rs). Each element type must convert to the target's, as a fresh
//! tuple's do (`widens`); a union target with one tuple member (`[A, B] | null`) takes the view
//! as that member.

use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The place `h` of a tuple type where `exp`, a tuple type of other element types (or a
    /// nullable or union with one), is expected: a view of `h`. `Err(h)` otherwise.
    pub(super) fn dynamic_tuple_view(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !matches!(self.cx.ty.kind(h.ty), TyKind::Tuple(_)) {
            return Err(h);
        }
        let Some(tup) = self.tuple_member(exp) else {
            return Err(h);
        };
        // A tuple of a type parameter's values converts per instantiation: not a view.
        if tup == h.ty
            || !crate::body::places::is_place(&h)
            || self.cx.has_type_params(h.ty)
            || self.cx.holds_lock(h.ty)
            || !self.widens(h.ty, tup)
        {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let orig = h.clone();
        let Ok(a) = self.try_coerce(h, any) else {
            return Err(orig);
        };
        let Ok(v) = self.coerce_dynamic(a, tup, true) else {
            return Err(orig);
        };
        if tup == exp {
            return Ok(v);
        }
        self.try_coerce(v, exp).map_err(|_| orig)
    }

    /// A conversion of an `any` to `t` here: when `t` holds a tuple, the view it may make reads
    /// and writes that tuple's elements through `any`, so the `any` tables need the member slots.
    pub(super) fn note_tuple_view_target(&mut self, t: TyId) {
        if self.tuple_member(t).is_some() {
            self.note_dyn_members();
        }
    }

    /// `t` itself when it is a tuple type, else the one tuple member of the union (or nullable)
    /// `t`.
    fn tuple_member(&mut self, t: TyId) -> Option<TyId> {
        if matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) {
            return Some(t);
        }
        let mut inner = t;
        while let Some(p) = self.cx.ty.opt_payload(inner) {
            inner = p;
        }
        if inner != t && matches!(self.cx.ty.kind(inner), TyKind::Tuple(_)) {
            return Some(inner);
        }
        let members = self.cx.union_members(inner)?;
        let mut tuples = members
            .into_iter()
            .filter(|m| matches!(self.cx.ty.kind(*m), TyKind::Tuple(_)));
        match (tuples.next(), tuples.next()) {
            (Some(a), None) => Some(a),
            _ => None,
        }
    }
}
