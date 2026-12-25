//! A value beside a nothing that comes from elsewhere: `a && b` on a missing `a`, `await` of a
//! missing promise. The result has the value's type with that nothing added, so that a `null` and
//! an `undefined` stay apart; `null | undefined` alone is an option of `never` with both.

use velt_common::Span;

use crate::any::Dynamic;
use crate::body::FnCx;
use crate::hir::{self, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `t | n`. An `any` / `unknown` holds its nothings itself, and `void` is `undefined`.
    pub(super) fn type_or_nothing(&mut self, t: TyId, n: Nothing) -> TyId {
        if (self.cx.dynamic(t)).is_some_and(|d| d != Dynamic::Object) {
            return t;
        }
        let (core, own) = match *self.cx.ty.kind(t) {
            _ if t == self.cx.ty.unit && n == Nothing::Undefined => return t,
            _ if t == self.cx.ty.unit => (self.cx.ty.never, Some(Nothing::Undefined)),
            TyKind::Option(p, own) => (p, Some(own)),
            _ => (t, None),
        };
        self.cx.ty.option_of(core, own.map_or(n, |o| o.join(n)))
    }

    /// `h` as `to`, a [`Self::type_or_nothing`] of its type.
    pub(super) fn beside_nothing(&mut self, h: hir::Expr, to: TyId) -> hir::Expr {
        if h.ty == to {
            return h;
        }
        let h = match h.ty == self.cx.ty.unit {
            true => self.void_as_undefined(h),
            false => h,
        };
        self.coerce(h, to)
    }

    /// `h`, a `null | undefined` alone, as `to`, which holds both.
    pub(super) fn nothings_as(&mut self, h: hir::Expr, to: TyId) -> hir::Expr {
        let span = h.span;
        let arms = [Nothing::Null, Nothing::Undefined].map(|n| hir::Arm {
            pat: match n {
                Nothing::Null => self.one_nothing_pat(n, h.ty, span),
                _ => self.pat(hir::PatKind::Wildcard, h.ty, span),
            },
            guard: None,
            body: self.nothing_beside(n, to, span),
        });
        let kind = hir::ExprKind::Match {
            scrutinee: Box::new(h),
            arms: arms.into(),
        };
        self.mk(kind, to, span)
    }

    /// The nothing `n` as a value of `t`, a [`Self::type_or_nothing`] of `n`.
    pub(super) fn nothing_beside(&mut self, n: Nothing, t: TyId, span: Span) -> hir::Expr {
        if t == self.cx.ty.unit {
            return self.unit_expr(span);
        }
        match self.cx.dynamic(t) {
            Some(d) if d != Dynamic::Object => self.dynamic_nothing(n, t, span),
            _ => self.nothing_value(n, t, span),
        }
    }
}
