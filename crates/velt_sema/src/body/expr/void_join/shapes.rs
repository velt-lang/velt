//! The shapes of functions and statements [`super`] looks at: arrows, names, bodies that may not
//! complete or suspend, returned values.

use std::borrow::Cow;

use velt_common::Span;
use velt_syntax::ast;

use crate::body::expr::callback::synth;

/// The name and the value of the property `p` of an object literal.
pub(super) fn prop(p: &ast::ObjectProp) -> Option<(&ast::Ident, Cow<'_, ast::Expr>)> {
    match p {
        ast::ObjectProp::KeyValue(name, v) => Some((name, Cow::Borrowed(v))),
        ast::ObjectProp::Shorthand(name) => {
            let value = synth(ast::ExprKind::Ident(name.clone()), name.span);
            Some((name, Cow::Owned(value)))
        }
        _ => None,
    }
}

/// May a statement of `stmts` not complete (a call of a function giving `never`, a `throw`, a
/// loop), so the end of the function may not be reached (told without types)?
pub(super) fn may_not_complete(stmts: &[ast::Stmt]) -> bool {
    use ast::{ExprKind as E, StmtKind as S};
    stmts.iter().any(|s| match &s.kind {
        S::Expr(e) => !matches!(e.kind, E::Assign { .. } | E::Update { .. }),
        S::Var(v) => v
            .init
            .as_ref()
            .is_some_and(|e| matches!(e.kind, E::Call { .. } | E::Await(_) | E::New { .. })),
        S::Block(b) | S::Unsafe(b) => may_not_complete(&b.stmts),
        S::If { els: None, .. } => false,
        S::Throw(_)
        | S::If { .. }
        | S::Try { .. }
        | S::Switch { .. }
        | S::While { .. }
        | S::DoWhile { .. }
        | S::For { .. }
        | S::ForOf { .. }
        | S::Labeled { .. } => true,
        _ => false,
    })
}

/// Does block `b` hold an `await` or a `yield` (in nested functions too: told without types)?
pub(super) fn suspends(b: &ast::Block) -> bool {
    struct Find(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            self.0 |= matches!(
                e.kind,
                ast::ExprKind::Await(_) | ast::ExprKind::Yield { .. }
            );
        }
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::ForOf { is_await: true, .. });
        }
    }
    let mut find = Find(false);
    velt_syntax::visit::walk_block(b, &mut find);
    find.0
}

/// Is `e` an arrow with a parameter whose type is not written?
pub(super) fn takes_untyped(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Arrow { params, .. } if params.iter().any(|p| p.ty.is_none()))
}

pub(super) fn is_arrow(e: &ast::Expr) -> bool {
    matches!(e.kind, ast::ExprKind::Arrow { .. })
}

pub(super) fn is_name(e: &ast::Expr) -> bool {
    matches!(
        e.kind,
        ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. }
    )
}

/// May `e` be a function (told without its type)?
pub(super) fn may_be_fn(e: &ast::Expr) -> bool {
    use ast::ExprKind as A;
    is_arrow(e)
        || is_name(e)
        || matches!(
            e.kind,
            A::Call { .. } | A::Index { .. } | A::NonNull(_) | A::Cast { .. } | A::Await(_)
        )
        || matches!(
            e.kind,
            A::Binary {
                op: ast::BinaryOp::Nullish | ast::BinaryOp::Or | ast::BinaryOp::And,
                ..
            }
        )
}

/// May the arrow body `b` give nothing (told without its types)? A block that returns only
/// calls (`{ return log.push(s); }`) may, as an expression body that is a call may.
pub(super) fn may_give_nothing(b: &ast::ArrowBody) -> bool {
    match b {
        ast::ArrowBody::Block(b) => {
            let mut vs = vec![];
            returned_values(b, &mut vs);
            vs.into_iter().all(expr_may_give_nothing)
        }
        ast::ArrowBody::Expr(e) => expr_may_give_nothing(e),
    }
}

fn expr_may_give_nothing(e: &ast::Expr) -> bool {
    // A `push` in it gives nothing (`inferred_result_pushes`): `[xs.push(s)][0]` is told by its
    // type, as it may be `void`.
    let mut pushes = vec![];
    inferred_result_pushes(e, &mut pushes);
    if !pushes.is_empty() {
        return true;
    }
    match &e.kind {
        ast::ExprKind::Paren(x) | ast::ExprKind::Await(x) => expr_may_give_nothing(x),
        ast::ExprKind::Cond { then, els, .. } => {
            expr_may_give_nothing(then) || expr_may_give_nothing(els)
        }
        ast::ExprKind::Unary { op, .. } => *op == ast::UnaryOp::Void,
        ast::ExprKind::Call { .. } => true,
        _ => false,
    }
}

/// `e`, or the arms of a conditional.
pub(super) fn arms<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => arms(x, out),
        ast::ExprKind::Cond { then, els, .. } => {
            arms(then, out);
            arms(els, out);
        }
        _ => out.push(e),
    }
}

/// The values of the `return`s of body `b`, outside nested functions.
pub(super) fn returned_values<'e>(b: &'e ast::Block, out: &mut Vec<&'e ast::Expr>) {
    b.stmts.iter().for_each(|s| stmt_returned(s, out));
}

fn stmt_returned<'e>(s: &'e ast::Stmt, out: &mut Vec<&'e ast::Expr>) {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(Some(e)) => out.push(e),
        S::If { then, els, .. } => {
            returned_values(then, out);
            if let Some(s) = els {
                stmt_returned(s, out);
            }
        }
        S::While { body, .. }
        | S::DoWhile { body, .. }
        | S::For { body, .. }
        | S::ForOf { body, .. } => returned_values(body, out),
        S::Block(b) | S::Unsafe(b) => returned_values(b, out),
        S::Labeled { body, .. } => stmt_returned(body, out),
        S::Switch { cases, .. } => {
            for c in cases {
                c.body.iter().for_each(|s| stmt_returned(s, out));
            }
        }
        S::Try {
            body,
            catch,
            finally,
        } => {
            returned_values(body, out);
            if let Some((_, c)) = catch {
                returned_values(c, out);
            }
            if let Some(f) = finally {
                returned_values(f, out);
            }
        }
        _ => {}
    }
}

/// The `push` call (`xs.push(x)`, told by its name) that is `e`, through parentheses only. It
/// gives its length only there, in place; where `e` is a function's inferred result, a branch of
/// a `?:`, an operand of `??`, `||` or `&&`, or awaited, it gives nothing, as before `push` gave
/// its length.
pub(crate) fn push_calls(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Paren(x) => push_calls(x, out),
        E::Call { callee, .. } => {
            if matches!(&callee.kind, E::Member { prop, .. } if prop.name == "push") {
                out.push(e.span);
            }
        }
        _ => {}
    }
}

/// The `push` calls (told by their name) anywhere in `e`, a function's inferred result, outside
/// the functions written in it: an inferred result never comes from `push`, so each gives
/// nothing there (`[xs.push(s)][0]` too), and the result's type is the one it had before `push`
/// gave its length.
pub(crate) fn inferred_result_pushes(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    #[derive(Default)]
    struct Find {
        pushes: Vec<Span>,
        fns: Vec<Span>,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                E::Arrow { .. } | E::Function(_) => self.fns.push(e.span),
                E::Call { callee, .. } => {
                    if matches!(&callee.kind, E::Member { prop, .. } if prop.name == "push") {
                        self.pushes.push(e.span);
                    }
                }
                E::Object(props) => {
                    for p in props {
                        if let ast::ObjectProp::Method(f) = p {
                            self.fns.push(f.body.span);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut find = Find::default();
    velt_syntax::visit::walk_expr(e, &mut find);
    let inside = |p: &Span, f: &Span| f.lo <= p.lo && p.hi <= f.hi;
    out.extend((find.pushes.into_iter()).filter(|p| !find.fns.iter().any(|f| inside(p, f))));
}

/// The operands of `e` where a `push` call gives nothing (`push_calls`): the branches of a `?:`,
/// both sides of `??`, `||` and `&&`, what is awaited, and the operands of a comma.
pub(crate) fn void_push_operands(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::{BinaryOp as B, ExprKind as E};
    match &e.kind {
        E::Cond { then, els, .. } => {
            push_calls(then, out);
            push_calls(els, out);
        }
        E::Binary {
            op: B::Nullish | B::Or | B::And,
            lhs,
            rhs,
        } => {
            push_calls(lhs, out);
            push_calls(rhs, out);
        }
        E::Await(x) => push_calls(x, out),
        E::Comma(items) => items.iter().for_each(|x| push_calls(x, out)),
        _ => {}
    }
}
