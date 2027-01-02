//! What a method read as a value is in the source: the paths it is read from, and the arrow it
//! stands for.

use velt_common::Span;
use velt_syntax::ast;

use super::synth;

/// Per parameter, its default when that is a literal; the list ends before the first
/// parameter with another default (which the function value does not take).
pub(in crate::body::expr) fn literal_defaults(params: &[ast::Param]) -> Vec<Option<ast::Expr>> {
    let mut out = vec![];
    for p in params {
        match &p.default {
            None => out.push(None),
            Some(e) if is_literal(e) => out.push(Some((**e).clone())),
            Some(_) => break,
        }
    }
    out
}

pub(in crate::body::expr) fn is_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Paren(x) => is_literal(x),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => matches!(expr.kind, ast::ExprKind::Lit(_)),
        _ => false,
    }
}

/// `(#m0, …) => recv.prop(#m0, …)`, its parameters taking `defaults`; with `discard`, a block
/// body that drops the result.
pub(in crate::body::expr) fn bound_arrow(
    recv: ast::Expr,
    prop: &ast::Ident,
    n: usize,
    defaults: &[Option<ast::Expr>],
    discard: bool,
    span: Span,
) -> ast::Expr {
    let name = |k: usize| ast::Ident {
        name: format!("#m{k}"),
        span,
    };
    let params = (0..n)
        .map(|k| ast::ArrowParam {
            name: name(k),
            pattern: None,
            ty: None,
            default: defaults.get(k).cloned().flatten().map(Box::new),
            optional: false,
            rest: false,
        })
        .collect();
    let callee = synth(
        ast::ExprKind::Member {
            object: Box::new(recv),
            prop: prop.clone(),
            optional: false,
        },
        span,
    );
    let call = synth(
        ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args: (0..n)
                .map(|k| synth(ast::ExprKind::Ident(name(k)), span))
                .collect(),
            optional: false,
        },
        span,
    );
    let body = if discard {
        ast::ArrowBody::Block(Box::new(ast::Block {
            stmts: vec![ast::Stmt {
                kind: ast::StmtKind::Expr(call),
                span,
            }],
            span,
        }))
    } else {
        ast::ArrowBody::Expr(Box::new(call))
    };
    synth(
        ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params,
            ret: None,
            throws: None,
            body,
            is_async: false,
        },
        span,
    )
}

/// `(#m0, …, #mn) => recv.prop(#m0, …, #mn)` of `n` parameters, the last one a rest parameter
/// with `rest`.
pub(crate) fn passing_arrow(
    recv: ast::Expr,
    prop: &ast::Ident,
    (n, rest): (usize, bool),
    span: Span,
) -> ast::Expr {
    let mut arrow = bound_arrow(recv, prop, n, &[], false, span);
    if let (true, ast::ExprKind::Arrow { params, body, .. }) = (rest, &mut arrow.kind) {
        if let Some(p) = params.last_mut() {
            p.rest = true;
        }
        if let ast::ArrowBody::Expr(call) = body {
            if let ast::ExprKind::Call { args, .. } = &mut call.kind {
                if let Some(last) = args.pop() {
                    args.push(synth(ast::ExprKind::Spread(Box::new(last)), span));
                }
            }
        }
    }
    arrow
}

pub(in crate::body::expr) fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => strip_parens(x),
        _ => e,
    }
}

/// `o.m` or `o.m.bind(o)`: the object and the method.
pub(in crate::body::expr) fn method_value_read(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Ident)> {
    match &strip_parens(e).kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } => Some((object, prop)),
        ast::ExprKind::Call {
            callee,
            type_args,
            args,
            optional: false,
        } if type_args.is_empty() => {
            let ast::ExprKind::Member {
                object: inner,
                prop: bind,
                optional: false,
            } = &callee.kind
            else {
                return None;
            };
            let ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } = &strip_parens(inner).kind
            else {
                return None;
            };
            match args.as_slice() {
                [this_arg] if bind.name == "bind" && same_path(object, this_arg) => {
                    Some((object, prop))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// A variable, `this`, or a path of fields of one.
pub(in crate::body::expr) fn is_path(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_path(object),
        _ => false,
    }
}

/// `a.b.c` for a path (`None` for other expressions).
pub(in crate::body::expr) fn path_text(e: &ast::Expr) -> Option<String> {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(x) => Some(x.name.clone()),
        ast::ExprKind::This => Some("this".into()),
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } => Some(format!("{}.{}", path_text(object)?, prop.name)),
        _ => None,
    }
}

/// Do `a` and `b` name the same variable, `this` or path of fields?
pub(in crate::body::expr) fn same_path(a: &ast::Expr, b: &ast::Expr) -> bool {
    match (&strip_parens(a).kind, &strip_parens(b).kind) {
        (ast::ExprKind::Ident(x), ast::ExprKind::Ident(y)) => x.name == y.name,
        (ast::ExprKind::This, ast::ExprKind::This) => true,
        (
            ast::ExprKind::Member {
                object: x,
                prop: p,
                optional: false,
            },
            ast::ExprKind::Member {
                object: y,
                prop: q,
                optional: false,
            },
        ) => p.name == q.name && same_path(x, y),
        _ => false,
    }
}
