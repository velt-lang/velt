//! Elements of a `[X, ...A]` value (`TyOp::TupleRest`, #943, #4885) in a generic body
//! instantiated with an array `A = T[]`: the value is an array there (`readonly [X, ...T[]]`,
//! velt_sema `array_rest.rs`), whose elements are of the union `U` of `X` and `T`. Sema reads an
//! element before the spread as `Field`; here it is the array's element, as `t[0]` on the array
//! would be, through views too, and where `U` is wider than `X`, its member `X`
//! (`UnwrapVariant`, which tests the member: an array this is a view of may have changed). A
//! write (`t[0] = v`) is made through the same place. Sema refuses an instantiation whose `X`
//! is no member of `U`.

use std::collections::VecDeque;

use velt_sema::hir::{self, TyId, TyKind, UseMode};

use super::FnLower;
use crate::vir::{Operand, Place};

impl FnLower<'_, '_> {
    /// The concrete type of `base` when it is a `[X, ...A]` instantiated with an array `A`.
    pub(super) fn tuple_rest_array(&mut self, base: &hir::Expr) -> Option<TyId> {
        if !matches!(
            self.cx.kind(base.ty),
            TyKind::Op(hir::TyOp::TupleRest(_), _)
        ) {
            return None;
        }
        let bty = self.sub(base.ty);
        matches!(self.cx.kind(bty), TyKind::Array(_)).then_some(bty)
    }

    /// `base.index` on such a `base` as the read of the array's element (module docs).
    fn tuple_rest_element(
        &mut self,
        base: &hir::Expr,
        index: u32,
        mode: UseMode,
    ) -> Option<hir::Expr> {
        let bty = self.tuple_rest_array(base)?;
        let (TyKind::Op(_, parts), TyKind::Array(elem)) =
            (self.cx.kind(base.ty), self.cx.kind(bty))
        else {
            super::ice("an array of a tuple with a spread")
        };
        let want = self.sub(parts[index as usize]);
        let span = base.span;
        let at = |kind, ty| hir::Expr { kind, ty, span };
        let usize_ = self.cx.intern(TyKind::Int(hir::IntTy::USize));
        let lit = at(
            hir::ExprKind::Lit(hir::Lit::Int(velt_common::U128::new(index.into()))),
            usize_,
        );
        let read = hir::ExprKind::Index {
            base: Box::new(base.clone()),
            index: Box::new(lit),
            mode,
        };
        let mut e = at(read, elem);
        if elem == want {
            return Some(e);
        }
        // Both levels of a `T | null | undefined`.
        while let TyKind::Option(payload, _) = self.cx.kind(e.ty) {
            e = at(hir::ExprKind::UnwrapSome(Box::new(e), mode), payload);
            if payload == want {
                return Some(e);
            }
        }
        let variant = (self.union_members(e.ty).iter()).position(|&m| m == want);
        let variant = variant.unwrap_or_else(|| super::ice("an element no member of the union"));
        let part = hir::ExprKind::UnwrapVariant {
            expr: Box::new(e),
            variant: variant as u32,
            mode,
        };
        Some(at(part, want))
    }

    /// `base.index` as a value used in `mode`, shared for a move (the array keeps its element).
    /// `None` for another base.
    pub(super) fn tuple_rest_array_field(
        &mut self,
        base: &hir::Expr,
        index: u32,
        mode: UseMode,
    ) -> Option<Operand> {
        let moved = mode == UseMode::Move;
        let read = match moved {
            true => UseMode::Borrow,
            false => mode,
        };
        let e = self.tuple_rest_element(base, index, read)?;
        let v = self.expr(&e);
        Some(match moved && !self.dead() {
            true => {
                let s = self.share_value(v, e.ty);
                self.own_value(s, e.ty)
            }
            false => v,
        })
    }

    /// `place_indices` for `e` (`base.index`) on such a `base`; `false` for another place.
    pub(super) fn tuple_rest_array_indices(
        &mut self,
        e: &hir::Expr,
        out: &mut VecDeque<Operand>,
    ) -> bool {
        let Some(element) = self.tuple_rest_field_element(e) else {
            return false;
        };
        self.place_indices(&element, out);
        true
    }

    /// Reports an assignment to `place` when it is such an element itself (`t[0] = v`): the
    /// caller's value is a tuple the array is a view of, which an element can't be stored into
    /// yet (#924; it would stop the program). A write into the element (`t[0].n = v`,
    /// `t[0].push(x)`) reaches the caller's.
    pub(super) fn refuse_tuple_rest_write(&mut self, place: &hir::Expr) {
        let hir::ExprKind::Field { base, .. } = &place.kind else {
            return;
        };
        if self.tuple_rest_array(base).is_none() {
            return;
        }
        let d = velt_common::Diagnostic::error(
            "cannot assign to an element of a tuple with a spread where the type argument of the spread is an array (#4885)",
            place.span,
        );
        let d = self.at_instance(d, "readonly [X, ...T[]]", place.span).with_note(
            "the tuple is read-only at this call; pass a tuple type as the type argument (`[A, B]` instead of `T[]`), or return the new tuple",
        );
        if !super::any_cast_lacks::same_error(&self.cx.instance_errors, &d) {
            self.cx.instance_errors.push(d);
        }
    }

    fn tuple_rest_field_element(&mut self, e: &hir::Expr) -> Option<hir::Expr> {
        let hir::ExprKind::Field { base, index, mode } = &e.kind else {
            return None;
        };
        self.tuple_rest_element(base, *index, *mode)
    }

    /// Is `base` a `[X, ...A]` instantiated as another type than a tuple (a union of tuples,
    /// `tuple_rest_union.rs`, or an array)?
    pub(super) fn tuple_rest_part(&mut self, base: &hir::Expr) -> bool {
        self.tuple_rest_union(base).is_some() || self.tuple_rest_array(base).is_some()
    }

    /// The place of `e` (`base.index`) on such a `base` (`place_expr_with`).
    pub(super) fn tuple_rest_place(&mut self, e: &hir::Expr, pre: &mut VecDeque<Operand>) -> Place {
        match self.tuple_rest_field_element(e) {
            Some(element) => self.place_expr_with(&element, pre),
            None => self.tuple_rest_union_place(e, pre),
        }
    }
}
