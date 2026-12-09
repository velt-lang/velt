//! The array parameter of an array method's callback (#1441): Node passes the array the method
//! was called on after the element and its index (`xs.map((x, i, arr) => …)`, the fourth argument
//! of `reduce` and `reduceRight`, after the accumulator). The standard library's callbacks take
//! no such parameter, so an arrow that declares it is checked without it, the parameter declared
//! at the start of its body as the array itself:
//! `xs.map((x, i) => { const arr = xs; … })`; a function value that takes it is called from an
//! arrow that passes it (`xs.map(show)`: `xs.map((#a0, #a1) => show(#a0, #a1, xs))`). An array
//! that is no variable or field path is evaluated once, first, into a hidden local the parameter
//! names, as the call's receiver.

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::is_pure_place;
use super::callback::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The methods whose callback takes the array third (after the element and its index).
const THIRD: [&str; 10] = [
    "map",
    "filter",
    "forEach",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
];

/// The methods whose callback takes the array fourth (after the accumulator).
const FOURTH: [&str; 2] = ["reduce", "reduceRight"];

impl FnCx<'_, '_> {
    /// `recv.m((…, arr) => body, …)` on an array whose callback declares the array parameter:
    /// the call with the arrow rewritten as the module docs say, `None` for another call.
    pub(super) fn array_param_callback(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let at = match prop.name.as_str() {
            m if THIRD.contains(&m) => 2,
            m if FOURTH.contains(&m) => 3,
            _ => return None,
        };
        let (first, rest) = args.split_first()?;
        let rewrite: fn(&ast::Expr, usize, &ast::Expr) -> ast::Expr = match &first.kind {
            ast::ExprKind::Arrow { params, .. } => {
                let p = params.get(at).filter(|_| params.len() == at + 1)?;
                if p.rest || p.default.is_some() {
                    return None;
                }
                with_array_param
            }
            _ => {
                let t = self.peek_ty(first)?;
                let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) else {
                    return None;
                };
                if params.len() != at + 1 || *rest {
                    return None;
                }
                passing_array
            }
        };
        if is_pure_place(object) {
            let t = self.peek_ty(object)?;
            self.cx.ty.array_elem(t)?;
            let arrow = rewrite(first, at, object);
            return Some(self.call_with(callee, object, prop, type_args, arrow, rest, exp, span));
        }
        let recv = self.expr(object, None, Want::Move);
        let array = self.cx.ty.array_elem(recv.ty).is_some();
        Some(self.with_temp("#array", recv, object.span, span, |cx, v| {
            let arrow = match array {
                true => rewrite(first, at, v),
                false => first.clone(),
            };
            cx.call_with(callee, v, prop, type_args, arrow, rest, exp, span)
        }))
    }

    /// The call `object.prop(arrow, ...rest)`.
    #[allow(clippy::too_many_arguments)]
    fn call_with(
        &mut self,
        callee: &ast::Expr,
        object: &ast::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        arrow: ast::Expr,
        rest: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let callee = ast::Expr {
            kind: ast::ExprKind::Member {
                object: Box::new(object.clone()),
                prop: prop.clone(),
                optional: false,
            },
            ..callee.clone()
        };
        let args: Vec<ast::Expr> = std::iter::once(arrow).chain(rest.iter().cloned()).collect();
        self.call(&callee, type_args, &args, false, exp, span)
    }
}

/// The arrow `arrow` without its parameter `at`, which its body declares first as `array`.
fn with_array_param(arrow: &ast::Expr, at: usize, array: &ast::Expr) -> ast::Expr {
    let mut arrow = arrow.clone();
    let at_span = arrow.span;
    let ast::ExprKind::Arrow { params, body, .. } = &mut arrow.kind else {
        return arrow;
    };
    let p = params.remove(at);
    let pattern = p.pattern.unwrap_or_else(|| ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: ast::PatternKind::Ident(p.name.clone()),
        span: p.name.span,
    });
    let decl = ast::Stmt {
        kind: ast::StmtKind::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern,
            ty: p.ty,
            init: Some(synth(array.kind.clone(), p.name.span)),
            span: p.name.span,
            c_const: false,
            c_global: None,
        }),
        span: p.name.span,
    };
    let block = match std::mem::replace(body, ast::ArrowBody::Block(empty(at_span))) {
        ast::ArrowBody::Block(mut b) => {
            b.stmts.insert(0, decl);
            b
        }
        ast::ArrowBody::Expr(e) => {
            let span = e.span;
            ast::Block {
                stmts: vec![
                    decl,
                    ast::Stmt {
                        kind: ast::StmtKind::Return(Some(*e)),
                        span,
                    },
                ],
                span,
            }
        }
    };
    *body = ast::ArrowBody::Block(block);
    arrow
}

/// The arrow `(#a0, …) => f(#a0, …, array)` with `at` parameters, of the function value `f`.
fn passing_array(f: &ast::Expr, at: usize, array: &ast::Expr) -> ast::Expr {
    let span = f.span;
    let names: Vec<ast::Ident> = (0..at)
        .map(|k| ast::Ident {
            name: format!("#a{k}"),
            span,
        })
        .collect();
    let params = names
        .iter()
        .map(|name| ast::ArrowParam {
            name: name.clone(),
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        })
        .collect();
    let mut args: Vec<ast::Expr> = names
        .into_iter()
        .map(|n| synth(ast::ExprKind::Ident(n), span))
        .collect();
    args.push(synth(array.kind.clone(), span));
    let call = synth(
        ast::ExprKind::Call {
            callee: Box::new(f.clone()),
            type_args: vec![],
            args,
            optional: false,
        },
        span,
    );
    synth(
        ast::ExprKind::Arrow {
            type_params: vec![],
            params,
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(call)),
            is_async: false,
        },
        span,
    )
}

fn empty(span: Span) -> ast::Block {
    ast::Block {
        stmts: vec![],
        span,
    }
}
