//! `Object.assign(f, ...sources)` onto a function value (#2554 A5, sigx's `compound`): a
//! JavaScript function is an object, and the sources' own properties are added to it. A Velt
//! function value keeps the properties a program gives it through `any` in std's table keyed by
//! its identity (std/lang/hooks/fn_props.velt, rt_abi.md "Function properties"), so each key is
//! written through the target held as `any` (`(f as any).k = source.k`), and the result is the
//! function itself, as in Node (`compound(P, s) === P`). A cast to a type with the keys reads them
//! back from the table (`f as F & { k: T }`).

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `t` a function type, or a type parameter whose constraint is one (`TMain extends F`)?
    pub(super) fn fn_assign_target(&self, t: TyId) -> bool {
        let t = match self.cx.ty.kind(t) {
            TyKind::Param(n) => match self.cx.constraint_of(*n) {
                Some(b) => b,
                None => return false,
            },
            _ => t,
        };
        matches!(
            self.cx.ty.kind(t),
            TyKind::Closure(_) | TyKind::FnPtr { .. }
        )
    }

    /// Is a source of type `t` copied by its entries onto a function: a `Record`, or a type
    /// parameter whose constraint is one (`TSub extends Record<string, F>`)?
    pub(super) fn fn_assign_entries_source(&self, t: TyId) -> bool {
        let t = match self.cx.ty.kind(t) {
            TyKind::Param(n) => match self.cx.constraint_of(*n) {
                Some(b) => b,
                None => return false,
            },
            _ => t,
        };
        self.record_args(t).is_some()
    }

    /// The temporary that holds the function target `tname` as `any`, through which its
    /// properties are written; its name.
    pub(super) fn fn_assign_any(
        &mut self,
        tname: &str,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> String {
        let name = format!("{tname}:any");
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
        let cast = synth(
            ast::ExprKind::Cast {
                expr: Box::new(ident(tname, span)),
                ty: any,
            },
            span,
        );
        let held = self.expr(&cast, None, Want::Move);
        self.named_temp(&name, held, lets);
        name
    }

    /// `for (const k of Object.keys(source)) target[k] = source[k];` of the function target held
    /// as `any` (`any_name`) and a record source `sname` (both temporaries in scope).
    pub(super) fn fn_assign_entries(
        &mut self,
        any_name: &str,
        sname: &str,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) {
        let key = format!("{sname}:key");
        let index = |object: &str| {
            synth(
                ast::ExprKind::Index {
                    object: Box::new(ident(object, span)),
                    index: Box::new(ident(&key, span)),
                    optional: false,
                    more: Vec::new(),
                },
                span,
            )
        };
        let assign = synth(
            ast::ExprKind::Assign {
                op: None,
                target: Box::new(index(any_name)),
                value: Box::new(index(sname)),
            },
            span,
        );
        let keys = synth(
            ast::ExprKind::Call {
                callee: Box::new(synth(
                    ast::ExprKind::Member {
                        object: Box::new(ident("Object", span)),
                        prop: ast::Ident {
                            name: "keys".into(),
                            span,
                        },
                        optional: false,
                    },
                    span,
                )),
                type_args: vec![],
                args: vec![ident(sname, span)],
                optional: false,
            },
            span,
        );
        let stmt = ast::Stmt {
            kind: ast::StmtKind::ForOf {
                kind: ast::VarKind::Const,
                pattern: ast::Pattern {
                    id: ast::NodeId(u32::MAX),
                    kind: ast::PatternKind::Ident(ast::Ident { name: key, span }),
                    span,
                },
                iter: keys,
                body: ast::Block {
                    stmts: vec![ast::Stmt {
                        kind: ast::StmtKind::Expr(assign),
                        span,
                    }],
                    span,
                },
                is_await: false,
            },
            span,
        };
        self.stmt(&stmt, lets);
    }
}

/// A read of the variable `name`.
fn ident(name: &str, span: Span) -> ast::Expr {
    synth(
        ast::ExprKind::Ident(ast::Ident {
            name: name.to_string(),
            span,
        }),
        span,
    )
}
