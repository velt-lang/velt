//! Tests that read a field a constructor may leave unset (#4298) as `undefined` where it is:
//! `typeof x.f === tag` and `x.f ?? d` on a field read whose type holds a pointer (an array, a
//! tuple, an object type, a promise, a symbol). They test `fieldLeftUnset(x.f)` first, which
//! lowering makes `false` and nothing more for a field that is always set, and read the value
//! only where it is set.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `fieldLeftUnset(s)`, where `s` reads a field (a place) whose type holds a pointer that a
    /// constructor letting `this` escape may leave null.
    pub(super) fn left_unset_test(&mut self, s: &hir::Expr, span: Span) -> Option<hir::Expr> {
        if !matches!(s.kind, H::Field { .. }) || !is_place(s) {
            return None;
        }
        let pointer = match self.cx.ty.kind(s.ty) {
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Promise(..) | TyKind::Symbol => true,
            TyKind::Adt(..) => self.cx.class_of(s.ty).is_none(),
            _ => false,
        };
        let b = self.cx.ty.bool_;
        pointer.then(|| self.intrinsic(hir::Intrinsic::FieldLeftUnset, vec![s.clone()], b, span))
    }

    /// `typeof s` of the checked operand `s` (type_tests.rs `typeof_value`). A field of an inline
    /// object or tuple type (`{ a: Sq }`), which a constructor may leave unset with a null pointer
    /// in it, is `"undefined"` where it is unset (`fieldLeftUnset`), its value read only where it
    /// is set.
    pub(super) fn unset_typeof(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let inline = matches!(self.cx.ty.kind(s.ty), TyKind::Tuple(_))
            || (matches!(self.cx.ty.kind(s.ty), TyKind::Adt(..))
                && self.cx.class_of(s.ty).is_none());
        let unset = inline.then(|| self.left_unset_test(&s, span)).flatten();
        let Some(unset) = unset else {
            return self.typeof_of(s, span);
        };
        let str_ = self.cx.ty.str_;
        let undefined = self.str_lit("undefined", span);
        let rest = self.typeof_of(s, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(undefined),
            els: Box::new(rest),
        };
        self.mk(kind, str_, span)
    }

    /// `typeof e === tag` (`negate`: `!==`). On an unset field (`left_unset_test`) the answer
    /// is the one for `undefined`, and the value is not read.
    pub(crate) fn typeof_test(
        &mut self,
        operand: &ast::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.global_typeof_test(operand, tag, negate, span) {
            return h;
        }
        let s = self.type_test_operand(operand);
        let s = self.param_as_any(s);
        let Some(unset) = self.left_unset_test(&s, span) else {
            return self.typeof_test_of(s, tag, negate, span);
        };
        let b = self.cx.ty.bool_;
        let then = self.mk(
            H::Lit(hir::Lit::Bool((tag == "undefined") != negate)),
            b,
            span,
        );
        let els = self.typeof_test_of(s, tag, negate, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, b, span)
    }

    /// `s ?? d` on a field read `s` whose type has no `null` (never_null.rs): `d` where the field
    /// is unset, else `s`.
    pub(super) fn unset_nullish(&mut self, s: hir::Expr, d: hir::Expr, span: Span) -> hir::Expr {
        let Some(unset) = self.left_unset_test(&s, span) else {
            return s;
        };
        let ty = s.ty;
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(s),
        };
        self.mk(kind, ty, span)
    }
}
