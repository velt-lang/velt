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
        // Any existing tuple, a place or a call's result (`id(t)`), is one value: its view.
        if tup == h.ty
            || self.cx.has_type_params(h.ty)
            || self.cx.holds_lock(h.ty)
            || !self.views_as(h.ty, tup)
        {
            return Err(h);
        }
        let orig = h.clone();
        let v = self.tuple_view_through_any(h, tup)?;
        if tup == exp {
            return Ok(v);
        }
        self.try_coerce(v, exp).map_err(|_| orig)
    }

    /// `h as target` of an existing tuple as a tuple type whose elements are each narrower or
    /// wider than its own (`v as [St, string]` of a `v: [object, string]`): a view of it, as
    /// `h as unknown as target` is, never a copy: TypeScript keeps the one array. The caller
    /// (narrowing_casts.rs `tuple_assertion`) checks the elements first. `Err(h)` otherwise.
    pub(super) fn tuple_assertion_view(
        &mut self,
        h: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.views_by_assertion(h.ty, target) {
            return Err(h);
        }
        self.tuple_view_through_any(h, target)
    }

    /// Is a tuple of type `from` asserted to `target` its view ([`Self::tuple_assertion_view`]),
    /// when an `any` can hold it?
    pub(super) fn views_by_assertion(&mut self, from: TyId, target: TyId) -> bool {
        from != target
            && !self.cx.has_type_params(from)
            && !self.cx.has_type_params(target)
            && !self.cx.holds_lock(from)
            && self.asserts_as(from, target)
            && self.any_ty().is_some()
    }

    /// `AnyTo(tup, h as any)`: the view of the tuple `h` as the tuple type `tup`.
    fn tuple_view_through_any(&mut self, h: hir::Expr, tup: TyId) -> Result<hir::Expr, hir::Expr> {
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let orig = h.clone();
        let Ok(a) = self.try_coerce(h, any) else {
            return Err(orig);
        };
        self.coerce_dynamic(a, tup, true).map_err(|_| orig)
    }

    /// May a tuple of type `from` be asserted to the tuple type `to` as a view: each element
    /// converts one way or the other, or is a tuple that may?
    fn asserts_as(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Tuple(xs), TyKind::Tuple(ys)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return false;
        };
        xs.len() == ys.len()
            && (xs.into_iter().zip(ys)).all(|(a, b)| {
                self.converts_to(a, b) || self.converts_to(b, a) || self.asserts_as(a, b)
            })
    }

    /// A call's result where a tuple of other element types is expected, when the callee returns
    /// a value of a type parameter (`id(t)`): a value its caller gave it, never a new one, so the
    /// result is viewed as [`Self::dynamic_tuple_view`] views a place. Any other call's result
    /// is rebuilt when the callee returns new tuples, which a write of another element type
    /// needs (`[number, string]` from `numPair()` as `[number | string, string]`, then a string
    /// written), and refused otherwise (`fresh_returns`): which one is known only once every body
    /// is checked. `Err(h)` for anything but such a call.
    pub(super) fn generic_result_view(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let generic = match &h.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => {
                self.cx.adt(*d).is_none()
                    && matches!(self.cx.ty.kind(self.cx.fn_info(*d).ret), TyKind::Param(_))
            }
            _ => false,
        };
        if !generic {
            return Err(h);
        }
        self.dynamic_tuple_view(h, exp)
    }

    /// Does a tuple of type `from` view as the tuple type `to`: each element converts as a single
    /// value does, or is a tuple that views as the target's element (a view of it)?
    fn views_as(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Tuple(xs), TyKind::Tuple(ys)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return false;
        };
        xs.len() == ys.len()
            && from != to
            && (xs.into_iter().zip(ys)).all(|(a, b)| self.converts_to(a, b) || self.views_as(a, b))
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
