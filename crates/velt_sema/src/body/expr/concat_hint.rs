//! A string concatenation's operand: what it is decides its type, and `string` only types an
//! operand that has no type of its own (#4506).
//!
//! `"s" + xs.reduce(f, 0)` converts the number the reduce gives, so the string must not make
//! the reduce's accumulator a `string`; `"k" + JSON.parse(text)` has nothing but the string to
//! infer `T` from. So the operand is checked with no expected type first, and again with
//! `string` only when that check failed (the first one rolled back).

use velt_syntax::ast;

use super::method_value::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir;

impl FnCx<'_, '_> {
    /// `e`, an operand of a `+` (or `+=`) whose result is a string: checked without an
    /// expected type, or with `string` when that fails.
    pub(super) fn concat_side(&mut self, e: &ast::Expr, want: Want) -> hir::Expr {
        if !takes_hint(e) {
            return self.expr(e, None, want);
        }
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        let h = self.expr(e, None, want);
        if !self.cx.diags[diags..].iter().any(|d| d.is_error()) {
            return h;
        }
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        let str_ = self.cx.ty.str_;
        self.expr(e, Some(str_), want)
    }

    /// `s += e`'s `e`: a narrowed value appended as it is (`as_is_expr`), typed as
    /// `concat_side` says.
    pub(super) fn as_is_concat_side(&mut self, e: &ast::Expr) -> hir::Expr {
        let inner = strip_parens(e);
        let outer = self.raw_read.replace(inner.span);
        let mark = self.as_is_spans.len();
        self.mark_value(e, true);
        let h = self.concat_side(e, Want::Borrow);
        self.as_is_spans.truncate(mark);
        self.raw_read = outer;
        h
    }
}

/// Can an expected type change what `e` checks to? Not for a name, a member read, a literal
/// with a type of its own, a template or an operator with a fixed result.
fn takes_hint(e: &ast::Expr) -> bool {
    use ast::ExprKind as K;
    match &strip_parens(e).kind {
        K::Lit(l) => matches!(l, ast::Lit::Null),
        K::Ident(_)
        | K::This
        | K::Super
        | K::Template { .. }
        | K::Member { .. }
        | K::Index { .. }
        | K::Unary { .. }
        | K::Update { .. }
        | K::InstanceOf { .. }
        | K::NumArray(_) => false,
        _ => true,
    }
}
