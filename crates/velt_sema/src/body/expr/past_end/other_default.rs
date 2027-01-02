//! `xs[i] ?? d` where `d` is of another type than the elements (`scores[i] ?? "none"`,
//! `names[i] ?? null`): TypeScript types it as both. The element is taken as a `T | undefined`, which is
//! `undefined` past the end, so that `??` joins the two types as it does those of `o.score ?? "none"`.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::super::method_value::is_path;
use super::super::object_builtins::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Is the default `d` of another type than `ty`, the elements', as far as its code shows? Only what
    /// does not convert: told by what `typeof` answers, and only for a `d` that is known without a call.
    pub(in crate::body) fn another_default(&mut self, d: &ast::Expr, ty: TyId) -> bool {
        if self.cx.dynamic(ty).is_some() {
            return false;
        }
        let d = strip_parens(d);
        if crate::body::narrow::only_nothings(d) {
            return self.cx.ty.nothing_of(ty).is_none();
        }
        let t = match &d.kind {
            _ if super::super::ops::untyped(d) => self.cx.ty.f64,
            E::Lit(ast::Lit::Str(_)) | E::Template { .. } => self.cx.ty.str_,
            E::Lit(ast::Lit::Bool(_)) => self.cx.ty.bool_,
            _ if is_path(d) => match self.peek_ty(d) {
                Some(t) if self.cx.dynamic(t).is_none() => t,
                _ => return false,
            },
            // A new object, which no number or string is.
            E::Array(_) | E::Object(_) | E::New { .. } => {
                let tag = self.cx.typeof_tag(ty);
                return matches!(tag, "number" | "string" | "boolean");
            }
            _ => return false,
        };
        self.cx.typeof_tag(t) != self.cx.typeof_tag(ty) && !self.converts_to(t, ty)
    }

    /// The element `read`, of type `ty`, where `cond` holds, else `undefined`.
    pub(in crate::body) fn element_as_option(
        &mut self,
        cond: &ast::Expr,
        read: &ast::Expr,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        let opt = self.cx.ty.option_of(ty, hir::Nothing::Undefined);
        let cond = self.expr(cond, Some(self.cx.ty.bool_), Want::Move);
        let read = self.expr(read, Some(ty), Want::Move);
        let kind = hir::ExprKind::If {
            cond: Box::new(cond),
            then: Box::new(self.mk(hir::ExprKind::WrapSome(Box::new(read)), opt, span)),
            els: Box::new(self.mk(hir::ExprKind::Lit(hir::Lit::Null), opt, span)),
        };
        self.mk(kind, opt, span)
    }
}
