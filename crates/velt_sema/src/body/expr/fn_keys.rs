//! `"stamp" in f` for a function value `f` (#5477). A function is an object in JavaScript and may
//! have properties its type doesn't show, so the test asks the value: held as `any`, it has the
//! properties written through `any` (std/lang/hooks/fn_props.velt).
//!
//! A function with properties (`crate::callables`) converted to its plain function type is the
//! function alone, so the conversion gives it the properties the program tests for with `in`
//! (`Ctx::in_keys`), written as through `any`. A function type's value made from an `any` that holds
//! a function with properties leads back to that `any` (velt_vir `closure/fn_wrappers.rs`).

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E};

use super::callback::synth;
use crate::anon::ShapeField;
use crate::body::{FnCx, Want};
use crate::callables::is_hidden_field;
use crate::hir::{self, TyId, TyKind};
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// Is `t` a function type (or a closure's own type)?
    pub(super) fn is_function_value(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        )
    }

    /// The properties of callable object type `t` that the program tests functions for with `in`.
    pub(super) fn tested_properties(&mut self, t: TyId) -> Vec<ShapeField> {
        self.cx.ask(Question::InKeys);
        if self.cx.in_keys.is_empty() || self.any_ty().is_none() {
            return vec![];
        }
        let mut fields = self.cx.public_fields(t);
        fields.retain(|f| !is_hidden_field(&f.name) && self.cx.in_keys.contains(&f.name));
        fields
    }

    /// A callable object `h` where the function type `exp` is expected.
    pub(super) fn callable_coerced(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.frameless() && !self.tested_properties(h.ty).is_empty() {
            return self.in_frame(h, exp, false);
        }
        let f = self.callable_as_plain_fn(h.clone());
        self.try_coerce(f, exp).map_err(|_| h)
    }

    /// A callable object `h` as its plain function type, with the properties the program tests
    /// functions for (`tested_properties`).
    pub(super) fn callable_as_plain_fn(&mut self, h: hir::Expr) -> hir::Expr {
        let tested = self.tested_properties(h.ty);
        if tested.is_empty() {
            return self.callable_as_fn(h);
        }
        let span = h.span;
        let h = self.share_if_place(h);
        self.with_temp("<callable>", h, span, span, |s, object| {
            let whole = s.expr(object, None, Want::Borrow);
            let f = s.callable_as_fn(whole);
            s.with_temp("<function>", f, span, span, |s, f| {
                let mut stmts = vec![];
                for p in tested {
                    let write = keep_property(object, f, &p.name, p.optional, span);
                    let h = s.expr_stmt(&write);
                    stmts.push(hir::Stmt {
                        kind: hir::StmtKind::Expr(h),
                        span,
                    });
                }
                let f = s.expr(f, None, Want::Move);
                s.with_temps_value(stmts, f)
            })
        })
    }
}

/// `(f as any).name = object.name`, where `name in object` when the property is `optional`.
fn keep_property(
    object: &ast::Expr,
    f: &ast::Expr,
    name: &str,
    optional: bool,
    span: Span,
) -> ast::Expr {
    let syn = |kind| synth(kind, span);
    let prop = ast::Ident {
        name: name.into(),
        span,
    };
    let member = |object: ast::Expr| {
        syn(E::Member {
            object: Box::new(object),
            prop: prop.clone(),
            optional: false,
        })
    };
    let any = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "any".into(),
                span,
            }],
            args: vec![],
        },
        span,
    };
    let held = syn(E::Cast {
        expr: Box::new(f.clone()),
        ty: Box::new(any),
    });
    let write = syn(E::Assign {
        op: None,
        target: Box::new(member(syn(E::Paren(Box::new(held))))),
        value: Box::new(member(object.clone())),
    });
    if !optional {
        return write;
    }
    let present = syn(E::Binary {
        op: BinaryOp::In,
        lhs: Box::new(syn(E::Lit(ast::Lit::Str(name.into())))),
        rhs: Box::new(object.clone()),
    });
    syn(E::Binary {
        op: BinaryOp::And,
        lhs: Box::new(present),
        rhs: Box::new(write),
    })
}
