//! Where `push` gives its new length: only as a bare call in place (an initializer, an operand,
//! an argument, a condition, a `return` with a written result type). Everywhere else it gives
//! nothing, as before it gave its length: where its type is joined with others' (a branch of a
//! `?:`, an element of an array literal, a value of an object literal), where `void` is expected,
//! an awaited call, and every `push` in a function's inferred result, so no function's type
//! comes from `push` (`push_items.rs::push_dropped`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;

impl FnCx<'_, '_> {
    /// Is `e` (through parentheses) a `push` call on an array, one this rule may make give
    /// nothing (a number in TypeScript)? A `push` method of another type is the type's own; a
    /// receiver that isn't a path counts as an array, as the rule tells pushes by name.
    pub(super) fn array_push(&mut self, e: &ast::Expr) -> bool {
        let e = super::object_builtins::strip_parens(e);
        let ast::ExprKind::Call { callee, .. } = &e.kind else {
            return false;
        };
        let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
            return false;
        };
        if prop.name != "push" {
            return false;
        }
        let Some(t) = self.peek_ty(object) else {
            return true;
        };
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        super::object_builtins::is_array_ty(self.cx, t)
    }
}

/// The `push` call (`xs.push(x)`, `mb?.push(x)`, told by its name) that is `e`, through
/// parentheses only.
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

/// The `push` calls anywhere in `e`, a function's inferred result, outside the functions written
/// in it (`[xs.push(s)][0]` too): each gives nothing there. A `push` on the left of `??` keeps
/// its length, which the `??` gives (`(s) => out.push(s) ?? 0` returns a number, #4585).
pub(crate) fn inferred_result_pushes(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    #[derive(Default)]
    struct Find {
        pushes: Vec<Span>,
        fns: Vec<Span>,
        kept: Vec<Span>,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                E::Arrow { .. } | E::Function(_) => self.fns.push(e.span),
                E::Binary {
                    op: ast::BinaryOp::Nullish,
                    lhs,
                    ..
                } => push_calls(lhs, &mut self.kept),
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
    out.extend(
        find.pushes
            .into_iter()
            .filter(|p| !find.fns.iter().any(|f| inside(p, f)) && !find.kept.contains(p)),
    );
}

/// The operands of `e` where a `push` call gives nothing (`push_calls`): where its type is joined
/// with others' (a branch of a `?:`, an element of an array literal with no element type written
/// for it), through the array and object literals written there (`[[xs.push(1)], [note()]]`,
/// `ok ? { n: xs.push(1) } : { n: note() }`), and what is awaited. `typed`: `e` is checked
/// against a tuple or an array of numbers, whose elements are each in place.
pub(crate) fn void_push_operands(e: &ast::Expr, typed: bool, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Cond { then, els, .. } => {
            joined(then, out);
            joined(els, out);
        }
        E::Array(xs) if !typed => {
            for x in xs {
                joined(x, out);
            }
        }
        E::Await(x) => push_calls(x, out),
        _ => {}
    }
}

/// The `push` calls `e` gives as a joined value: `e` itself, or written in the array and object
/// literals it is (elements, spread or not, and values).
fn joined(e: &ast::Expr, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Paren(x) | E::Spread(x) => joined(x, out),
        E::Array(xs) => {
            for x in xs {
                joined(x, out);
            }
        }
        E::Object(props) | E::StructLit { props, .. } => {
            for p in props {
                if let ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) = p {
                    joined(x, out);
                }
            }
        }
        _ => push_calls(e, out),
    }
}
