//! Where `push` gives its new length: only as a bare call in place (an initializer, an operand,
//! an argument, a `return` with a written result type). Everywhere else it gives nothing, as
//! before it gave its length: a branch of a `?:`, an awaited call, and every `push` in a
//! function's inferred result, so no function's type comes from `push`
//! (`push_items.rs::push_dropped`).

use velt_common::Span;
use velt_syntax::ast;

/// The `push` call (`xs.push(x)`, told by its name) that is `e`, through parentheses only.
fn push_calls(e: &ast::Expr, out: &mut Vec<Span>) {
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

/// The `push` calls anywhere in `e`, a function's inferred result, outside the functions written
/// in it (`[xs.push(s)][0]` too): each gives nothing there.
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

/// The operands of `e` where a `push` call gives nothing (`push_calls`): the branches of a `?:`
/// and what is awaited.
pub(crate) fn void_push_operands(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Cond { then, els, .. } => {
            push_calls(then, out);
            push_calls(els, out);
        }
        E::Await(x) => push_calls(x, out),
        _ => {}
    }
}
