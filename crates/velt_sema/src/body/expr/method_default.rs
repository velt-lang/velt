//! `x.m ??= f` and `x.m ||= f` with `m` a method `x`'s interface requires (#6247: `seam.keepAlive
//! ??= keepAlive`, for an object of an older version of a package). Every object that converts to
//! the interface has the method, so the assignment never happens: `f` is checked as the method's
//! function type, and no code runs. A write of the method would ask every implementation for a
//! place to store it (`crate::iface_method_writes`), which a class has not.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `target op= value` as a statement, where `target` is such a method (module docs).
    pub(super) fn method_kept(
        &mut self,
        op: ast::BinaryOp,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &target.kind
        else {
            return None;
        };
        if !matches!(op, ast::BinaryOp::Nullish | ast::BinaryOp::Or) {
            return None;
        }
        let of = self.peek_ty(object)?;
        let ty = self.required_method(of, &prop.name)?;
        let value = self.expr_coerce(value, ty, Want::Move);
        let (unit, bool_) = (self.cx.ty.unit, self.cx.ty.bool_);
        let never = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, span);
        let stmts = vec![hir::Stmt {
            span,
            kind: hir::StmtKind::Expr(value),
        }];
        let then = super::accessor_rmw::block(stmts, None, span);
        let els = super::accessor_rmw::block(vec![], None, span);
        let kind = H::If {
            cond: Box::new(never),
            then: Box::new(self.mk(H::Block(then), unit, span)),
            els: Box::new(self.mk(H::Block(els), unit, span)),
        };
        Some(self.mk(kind, unit, span))
    }

    /// The function type of the method `name` of the interface `t`; `None` for a getter, a setter
    /// and a generic method.
    fn required_method(&mut self, t: TyId, name: &str) -> Option<TyId> {
        let TyKind::Dyn(d, args) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        let j = (self.cx.iface(d)?.methods.iter())
            .position(|m| m.name == name && !m.is_getter && m.generics.names.is_empty())?;
        self.cx.method_fn_ty(d, &args, j)
    }
}
