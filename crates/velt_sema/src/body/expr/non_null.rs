//! `x!`, and the present value of an option: checked, with another value in its place, or matched
//! (`matching`).

use velt_common::Span;
use velt_syntax::ast;

use super::matching::nothing_lit;
use crate::body::places::is_place;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// `x!` is `x ?? panic(…)`: TS trusts the assertion, Velt checks it. On a value that is never
    /// `null` it is the value itself, as in TS.
    pub(crate) fn non_null(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        self.non_null_of(inner, exp, want, false, span)
    }

    /// `x!` passed for a borrowed parameter: a variable (or a path of fields) stays where it
    /// is and the callee gets another reference to its value, as it gets the variable itself
    /// for `x` (#1196: `new WeakRef(k!)` keeps its target while `k` lives, as in JS, where the
    /// moved value would be dropped after the call).
    pub(crate) fn non_null_arg(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.non_null_of(inner, exp, Want::Borrow, true, span)
    }

    /// `inner!`; with `keep`, a place is not consumed (`non_null_arg`).
    fn non_null_of(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        if nothing_lit(inner).is_some() {
            return self.asserted_nothing(inner, exp, span);
        }
        let mut h = self.asserted_read(inner, exp, want, span);
        let payload = self.cx.ty.opt_payload(h.ty);
        if let (Want::Move, H::Global(d)) = (want, &h.kind) {
            // `const v = K!` takes over what `K` names, as `const v = K` does (a table is
            // reported by `force_move`).
            if !crate::body::pure_init::is_table(self.cx, *d) {
                let name = self.cx.global(*d).map(|g| g.name.clone());
                self.moved_out_of_const(*d, payload.unwrap_or(h.ty), span, name);
            }
        }
        if payload.is_none() {
            // `const v = q!` (a `q` known to be present) takes over what `q` names, as
            // `const v = q` does: a place used by value is moved (or shared, when used
            // again), not copied.
            if want == Want::Move && is_place(&h) {
                self.force_move(&mut h);
            }
            return h;
        }
        // In a `try` the error is one its `catch` takes, as a failed `x as T`'s is. In other code it ends
        // the program: a function that walks a tree by `n.left!` would be one that throws.
        let msg = match self.f.catch_depth > 0 && !self.cx.scopes[self.module].is_std {
            true => "type assertion failed: the value is null or undefined",
            false => "non-null assertion failed: the value is null",
        };
        let read = h.span;
        let h = self.non_null_present(h, msg, exp, keep, span);
        self.same_array_read(h.span, read);
        h
    }

    /// The payload of the nullable value `h`, or a panic with `msg` when it is nullish, which a `catch`
    /// takes where it is Node's `TypeError` (`hir::failed_presence`, #2691); with `keep`, a place is
    /// borrowed, not consumed.
    pub(crate) fn checked_present(
        &mut self,
        h: hir::Expr,
        msg: &str,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let msg = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Str(msg.into())),
            span,
        };
        self.checked_present_with(h, msg, exp, keep, span)
    }

    /// [`checked_present`](Self::checked_present) with the message computed by `msg` (a string
    /// expression, evaluated only when `h` is nullish).
    pub(crate) fn checked_present_with(
        &mut self,
        h: hir::Expr,
        msg: ast::Expr,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let mk = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        // The `catch` around it takes an error, whatever else the `try` does.
        self.note_cast_fault();
        let panic = mk(ast::ExprKind::Call {
            callee: Box::new(mk(ast::ExprKind::Ident(ast::Ident {
                name: "panic".into(),
                span,
            }))),
            type_args: vec![],
            args: vec![msg],
            optional: false,
        });
        let keep = keep && is_place(&h) && self.cx.dynamic(h.ty).is_none();
        self.nullish_checked_keeping(h, &panic, exp, keep, span)
    }

    /// `h ?? rhs` for an `rhs` written as an expression; with `keep`, a place is borrowed.
    pub(crate) fn present_or_expr(
        &mut self,
        h: hir::Expr,
        rhs: &ast::Expr,
        exp: Option<TyId>,
        keep: bool,
        span: Span,
    ) -> hir::Expr {
        let keep = keep && is_place(&h) && self.cx.dynamic(h.ty).is_none();
        self.nullish_checked_keeping(h, rhs, exp, keep, span)
    }

    /// `match s { present v => f(v), nothing => none }` for an option `s`, borrowing a place.
    pub(crate) fn present_match(
        &mut self,
        mut s: hir::Expr,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
        none: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let payload = self
            .present_payload(s.ty)
            .expect("ICE: present_match of a value that is never nothing");
        let (l, mode) = self.option_binding(&s, payload, "<present>", false);
        if mode == UseMode::Move {
            self.force_move(&mut s);
        }
        let v = self.mk(H::Local(l, mode), payload, span);
        let body = f(self, v);
        let (ty, sty) = (body.ty, s.ty);
        let some = self.pat(P::Binding(l, mode), payload, span);
        let (guard, rest) = self.present_guard(sty, l, payload, span);
        let arms = vec![
            hir::Arm {
                pat: self.present_pat(some, sty, span),
                guard: guard.map(Box::new),
                body,
            },
            hir::Arm {
                pat: rest,
                guard: None,
                body: none,
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }
}
