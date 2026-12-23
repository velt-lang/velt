//! `"stamp" in f` for a function value `f` (#5477). A function is an object in JavaScript and may
//! have properties its type doesn't show, so the test asks the value: held as `any`, it has the
//! properties written through `any` (std/lang/hooks/fn_props.velt).
//!
//! A function with properties (`crate::callables`) converted to its plain function type is the
//! function alone, so the conversion gives it the properties the program tests for with `in`
//! (`Ctx::in_keys`), written as through `any`. A conversion from `any` to a function type may
//! leave a property behind with nothing to tell: where the program has one, and functions that
//! may have the key, the test is an error as before ([`check`]).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, BinaryOp, ExprKind as E};

use super::callback::synth;
use crate::anon::ShapeField;
use crate::body::{FnCx, Want};
use crate::callables::{is_hidden_field, CALL_FIELD};
use crate::ctx::Ctx;
use crate::hir::{self, TyId, TyKind};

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
        if self.cx.in_keys.is_empty() || self.any_ty().is_none() {
            return vec![];
        }
        let mut fields = self.cx.public_fields(t);
        fields.retain(|f| !is_hidden_field(&f.name) && self.cx.in_keys.contains_key(&f.name));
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
        ty: any,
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

/// Once every body is checked: reports the tests whose answer a conversion from `any` to a
/// function type may have lost (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    let mut tests = std::mem::take(&mut cx.fn_key_tests);
    if tests.is_empty() || !cx.any_to_fn {
        return;
    }
    tests.sort_by_key(|(_, s)| (s.file, s.lo, s.hi));
    tests.dedup();
    let mut declared = rustc_hash::FxHashSet::default();
    for i in 0..cx.info.len() {
        let Some(a) = cx.adt(hir::DefId(i as u32)) else {
            continue;
        };
        if a.fields.first().is_some_and(|f| f.name == CALL_FIELD) {
            declared.extend(a.fields.iter().map(|f| f.name.clone()));
        }
    }
    for (key, at) in tests {
        if declared.contains(&key) || cx.in_keys.get(&key) == Some(&true) {
            cx.error(
                Diagnostic::error(format!("cannot tell whether a function has \"{key}\""), at)
                    .with_note("this program converts an `any` to a function type, which gives a function without the properties the value has; convert to a type that declares them, or test the `any`"),
            );
        }
    }
}
