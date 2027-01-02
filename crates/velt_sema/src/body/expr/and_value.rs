//! The value of `&&` where it is not a `boolean`, and what `&&` and `||` read of an operand
//! (`truthiness`).

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::truthiness::Test;
use crate::body::narrow::{nothing_word, Fact};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, LitValue, Nothing, PatKind as P, TyId};

impl FnCx<'_, '_> {
    /// `a && b` on a nullable object `a`: `b` (narrowed by `a`), or the nothing `a` is. The type
    /// is `b`'s with the nothings of `a`, so `null` and `undefined` stay apart.
    pub(super) fn and_value(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        when_true: &[Fact],
        span: Span,
    ) -> hir::Expr {
        // `a && null`: a `null` alone, whose type nothing else gives.
        let hint = match nothing_word(rhs) {
            Some("null") => Some(self.cx.ty.null_alone()),
            Some(_) => None,
            None => exp.filter(|e| self.cx.ty.core(*e).is_some()),
        };
        let r = self.scoped(when_true, |f| f.expr(rhs, hint, Want::Move));
        if r.ty == self.cx.ty.error {
            return r;
        }
        // (A call that gives nothing: `undefined`, as in `logical_operands`.)
        let r = match r.ty == self.cx.ty.unit && exp != Some(r.ty) {
            true => self.void_as_undefined(r),
            false => r,
        };
        let sty = s.ty;
        let missing = (self.cx.ty.nothing_of(sty)).expect("ICE: nullable `&&` operand");
        let ty = self.type_or_nothing(r.ty, missing);
        let body = self.beside_nothing(r, ty);
        let payload = self
            .present_payload(sty)
            .expect("ICE: nullable `&&` operand");
        let any = self.pat(P::Wildcard, payload, span);
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(any, sty, span),
            guard: None,
            body,
        }];
        for n in missing.each() {
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body: self.nothing_beside(n, ty, span),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }

    /// Notes the operands of `lhs op rhs` (at `span`) whose falsy value is never used, until
    /// `falsy_unused` has its length back, which is the result: the left one of a `||`, which goes
    /// on to the right one then, and both of a `&&` or the right one of a `||` whose own isn't.
    pub(super) fn note_falsy_unused(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> usize {
        let before = self.falsy_unused.len();
        let own = self.falsy_unused.contains(&span);
        let left = own || op == ast::BinaryOp::Or;
        for (e, unused) in [(lhs, left), (rhs, own)] {
            let e = strip_parens(e);
            if unused && matches!(e.kind, ast::ExprKind::Binary { .. }) {
                self.falsy_unused.push(e.span);
            }
        }
        before
    }

    /// The two values of `left && r` whose falsy value is never used (`(left && r) || other`): an
    /// `any` on the left is only tested there, so it is `undefined` in its place where `r` is of
    /// another type, and not converted to that.
    pub(super) fn falsy_any_left(
        &mut self,
        left: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> (hir::Expr, hir::Expr) {
        if !self.is_any(left.ty) || self.cx.dynamic(r.ty).is_some() || self.cx.ty.is_bottom(r.ty) {
            return (left, r);
        }
        let ty = self.type_or_nothing(r.ty, Nothing::Undefined);
        let r = self.beside_nothing(r, ty);
        (self.nothing_beside(Nothing::Undefined, ty, span), r)
    }
}

/// Is the one value of a literal type truthy?
pub(super) fn lit_truthy(v: &LitValue) -> bool {
    match v {
        LitValue::Str(s) => !s.is_empty(),
        LitValue::Int(_, n) => *n != 0,
        LitValue::Float(_, bits) => {
            let f = f64::from_bits(*bits);
            f != 0.0 && !f.is_nan()
        }
        LitValue::Bool(b) => *b,
    }
}

/// A narrowed nullable object (read as its payload) is used as the nullable value itself by
/// `&&` / `||`, so `user && user.name` keeps the type `string | null` it has without the
/// narrowing.
pub(super) fn renullable_object(cx: &mut FnCx<'_, '_>, h: hir::Expr) -> hir::Expr {
    if !matches!(h.kind, H::UnwrapSome(..)) || cx.test_of(h.ty) != Test::Object {
        return h;
    }
    match h.kind {
        H::UnwrapSome(base, _) => *base,
        _ => unreachable!("ICE: checked above"),
    }
}
