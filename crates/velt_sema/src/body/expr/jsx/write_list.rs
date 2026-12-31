//! Lists in written JSX (`write.rs`): `xs.map((x) => <…/>)` of an array and `Array.from({ length: n },
//! (_, i) => <…/>)` as loops that write each row.

use velt_common::Span;
use velt_syntax::ast;

use super::component::synthetic;
use super::write::{holds_jsx, ident, shown, Writing};
use crate::body::FnCx;
use crate::hir::TyKind;

impl FnCx<'_, '_> {
    /// `xs.map((x) => <…/>)` of an array, `Array.from({ length: n }, (_, i) => <…/>)`: a loop.
    pub(super) fn write_list(&mut self, t: &mut Writing<'_>, e: &ast::Expr) -> bool {
        let ast::ExprKind::Call {
            callee,
            args,
            optional: false,
            type_args,
        } = &e.kind
        else {
            return false;
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return false;
        };
        let Some(ast::ExprKind::Arrow {
            params,
            ret: None,
            is_async: false,
            body: ast::ArrowBody::Expr(row),
            ..
        }) = args.last().map(|a| &a.kind)
        else {
            return false;
        };
        let simple = params
            .iter()
            .all(|p| p.ty.is_none() && p.default.is_none() && !p.rest && !p.optional);
        if !type_args.is_empty() || !simple || !holds_jsx(row) || params.len() > 2 {
            return false;
        }
        let span = e.span;
        let bind = |p: &ast::ArrowParam| match &p.pattern {
            Some(p) => (**p).clone(),
            None => pattern(&p.name),
        };
        match (prop.name.as_str(), args.as_slice()) {
            ("map", [_]) if params.len() == 1 => {
                let array = self
                    .probe(object)
                    .is_some_and(|ty| matches!(self.cx.ty.kind(ty), TyKind::Array(_)));
                if !array {
                    return false;
                }
                let s = ast::StmtKind::ForOf {
                    kind: ast::VarKind::Const,
                    pattern: Box::new(bind(&params[0])),
                    iter: object.clone(),
                    body: shown(row),
                    is_await: false,
                };
                self.write_stmt(t, s, span);
                true
            }
            ("from", [source, _]) => {
                let of_array = matches!(&object.kind, ast::ExprKind::Ident(a) if a.name == "Array")
                    && !self.is_local_name("Array");
                let Some(n) = length_only(source).filter(|_| of_array) else {
                    return false;
                };
                // The first parameter is `undefined` for each: only a loop when nobody reads it.
                if params.first().is_some_and(|p| p.name.name != "_") {
                    return false;
                }
                let i = params
                    .get(1)
                    .map_or_else(|| "#i".to_string(), |p| p.name.name.clone());
                let at = Span::new(span.file, span.lo, span.lo);
                let (i, len) = (ident(&i, at), ident("#n", at));
                let zero = synthetic(ast::ExprKind::Lit(int(0)), at);
                let var = |kind, name: &ast::Expr, init: ast::Expr| {
                    let ast::ExprKind::Ident(id) = &name.kind else {
                        unreachable!("ICE: a loop's name")
                    };
                    ast::StmtKind::Var(Box::new(ast::VarDecl {
                        kind,
                        pattern: pattern(id),
                        ty: Some(Box::new(number(at))),
                        init: Some(init),
                        span: at,
                        c_const: false,
                        c_global: None,
                    }))
                };
                let test = ast::ExprKind::Binary {
                    op: ast::BinaryOp::Lt,
                    lhs: Box::new(i.clone()),
                    rhs: Box::new(len.clone()),
                };
                let next = ast::ExprKind::Assign {
                    op: Some(ast::BinaryOp::Add),
                    target: Box::new(i.clone()),
                    value: Box::new(synthetic(ast::ExprKind::Lit(int(1)), at)),
                };
                let mut body = shown(row);
                body.stmts.push(ast::Stmt {
                    kind: ast::StmtKind::Expr(synthetic(next, at)),
                    span: at,
                });
                let stmts = vec![
                    var(ast::VarKind::Const, &len, n.clone()),
                    var(ast::VarKind::Let, &i, zero),
                    ast::StmtKind::While {
                        cond: Box::new(synthetic(test, at)),
                        body,
                    },
                ];
                let stmts = stmts
                    .into_iter()
                    .map(|kind| ast::Stmt { kind, span: at })
                    .collect();
                self.write_stmt(t, ast::StmtKind::Block(ast::Block { stmts, span }), span);
                true
            }
            _ => false,
        }
    }
}

/// `n` of `{ length: n }`.
fn length_only(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Object(props) => match props.as_slice() {
            [ast::ObjectProp::KeyValue(k, n)] if k.name == "length" => Some(n),
            _ => None,
        },
        _ => None,
    }
}

fn int(value: u64) -> ast::Lit {
    ast::Lit::Int {
        value: velt_common::U128::from(u128::from(value)),
        suffix: None,
    }
}

fn pattern(name: &ast::Ident) -> ast::Pattern {
    ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: ast::PatternKind::Ident(name.clone()),
        span: name.span,
    }
}

fn number(span: Span) -> ast::TypeExpr {
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "number".to_string(),
                span,
            }],
            args: vec![],
        },
        span,
    }
}
