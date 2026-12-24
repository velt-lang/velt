//! `x.m ??= f` and `x.m ||= f` with `m` a method `x`'s interface requires (#6247: `seam.keepAlive
//! ??= keepAlive`, for an object of an older version of a package). An object converts to the
//! interface only with all its methods (one without `m` is refused there, before this statement),
//! so the method is kept: `f` is checked as the method's function type and not evaluated. What runs
//! is the receiver, once, with Node's `TypeError` where it is `null` or `undefined` (`null!`). A
//! write of the method would ask every implementation for a place to store it
//! (`crate::iface_method_writes`), which a class has not.
//!
//! One difference from Node: a `Proxy` whose `get` trap gives `undefined` for the method. Node calls
//! its `get` and `set` traps, here neither runs.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

const RECEIVER: &str = "<receiver>";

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
        let mut stmts = self.present_receiver(object, prop, span)?;
        let value = self.expr_coerce(value, ty, Want::Move);
        let (unit, bool_) = (self.cx.ty.unit, self.cx.ty.bool_);
        let never = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, span);
        let checked = vec![hir::Stmt {
            span,
            kind: hir::StmtKind::Expr(value),
        }];
        let then = super::accessor_rmw::block(checked, None, span);
        let els = super::accessor_rmw::block(vec![], None, span);
        let kind = H::If {
            cond: Box::new(never),
            then: Box::new(self.mk(H::Block(then), unit, span)),
            els: Box::new(self.mk(H::Block(els), unit, span)),
        };
        let kept = self.mk(kind, unit, span);
        stmts.push(hir::Stmt {
            span,
            kind: hir::StmtKind::Expr(kept),
        });
        let body = super::accessor_rmw::block(stmts, None, span);
        Some(self.mk(H::Block(body), unit, span))
    }

    /// `object` evaluated, and where it is `null` or `undefined` the read of its member `prop`, the
    /// `TypeError` of one through `any`, which a `catch` takes.
    fn present_receiver(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<Vec<hir::Stmt>> {
        let any = self.any_ty()?;
        let node = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let receiver = ast::Ident {
            name: RECEIVER.to_string(),
            span,
        };
        let h = self.expr(object, None, Want::Borrow);
        let h = self.share_if_place(h);
        self.push_scope();
        let local = self.new_local(RECEIVER, h.ty, false, span, LocalKind::Temp);
        let scope = self.f.scopes.last_mut().expect("ICE: no scope");
        scope.names.insert(RECEIVER.to_string(), local);
        let mut stmts = vec![hir::Stmt {
            span,
            kind: hir::StmtKind::Let {
                local,
                init: Some(h),
            },
        }];
        for (literal, nothing) in [
            (ast::Lit::Null, Nothing::Null),
            (ast::Lit::Undefined, Nothing::Undefined),
        ] {
            let test = node(ast::ExprKind::Binary {
                op: ast::BinaryOp::StrictEq,
                lhs: Box::new(node(ast::ExprKind::Ident(receiver.clone()))),
                rhs: Box::new(node(ast::ExprKind::Lit(literal))),
            });
            let cond = self.expr(&test, None, Want::Borrow);
            let value = self.dynamic_nothing(nothing, any, span);
            let read = hir::Stmt {
                span,
                kind: hir::StmtKind::Expr(self.member_of(value, prop, Want::Borrow, span)),
            };
            let then = super::accessor_rmw::block(vec![read], None, span);
            let els = super::accessor_rmw::block(vec![], None, span);
            let unit = self.cx.ty.unit;
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(self.mk(H::Block(then), unit, span)),
                els: Box::new(self.mk(H::Block(els), unit, span)),
            };
            let test = self.mk(kind, unit, span);
            stmts.push(hir::Stmt {
                span,
                kind: hir::StmtKind::Expr(test),
            });
        }
        self.pop_scope();
        Some(stmts)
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
