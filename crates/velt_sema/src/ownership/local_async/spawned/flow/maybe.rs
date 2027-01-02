//! The changes of a body that are not on every way through it (`if (r) r.v = 9`, `r?.add(1)`, one after an early
//! `return`, #8533): what the task changes may be lost, which is a warning.
//!
//! Left out is what a value makes for itself when it is first asked for it: a place that is tested for having
//! something, and set where it hasn't (`if (this.all == null) this.all = read()`, `if (!this.ready) { this.ready =
//! true; … }`), with the changes beside it; and, as most of those do the same, an entry of a `Map` or a `Set`. The
//! program makes it again where it asks for it.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Callee, Expr, ExprKind as E, Intrinsic as I, TyKind};

use super::super::Whose;
use super::{place, Access, Flow, Node, Walk, START};

/// A place tested for having something, and the node behind the test.
pub(super) type Test = (Node, Whose, Vec<String>);

impl Flow {
    /// Notes the places that `cond`, tested at `at`, asks whether there is something.
    pub(super) fn tests(&mut self, cx: &Ctx, cond: &Expr, at: Option<Node>) {
        let Some(at) = at else { return };
        let mut todo = vec![cond];
        while let Some(e) = todo.pop() {
            match &e.kind {
                E::Unary { expr, .. } => todo.push(expr),
                E::Logical { lhs, rhs, .. } | E::Binary { lhs, rhs, .. } => {
                    todo.extend([&**lhs, &**rhs]);
                }
                // `x == null`.
                E::Match { scrutinee, .. } => todo.push(scrutinee),
                E::Call {
                    callee: Callee::Intrinsic(I::Truthy | I::IsNull | I::IsNullish | I::HoldsNull),
                    args,
                } => todo.extend(args),
                _ => {
                    let asks = matches!(cx.ty.kind(e.ty), TyKind::Bool | TyKind::Option(..));
                    if let Some((v, fields)) = place(cx, e).filter(|_| asks) {
                        self.tested.push((at, v, fields));
                    }
                }
            }
        }
    }

    /// May the change `a` of a part of `v` be made, which isn't on every way through the body?
    pub(super) fn maybe(&self, v: Whose, a: &Access, span: Span) -> bool {
        let there = self.walk(Walk {
            from: &[START],
            stop: &[],
            cut: &[],
        });
        // (Of a library's methods, those that change how many elements an array has.)
        let known = !a.method || a.into.is_some() || self.lengths.contains(&span);
        there[a.at] && known && !self.first_asked(v, a.at)
    }

    /// Is `n` where a place in `v` is found to have nothing and is set?
    fn first_asked(&self, v: Whose, n: Node) -> bool {
        self.tested.iter().any(|(at, w, fields)| {
            let Some(asked) = self.from(v, *w, fields) else {
                return false;
            };
            // Behind the test, on one of the ways on from it.
            let without = self.walk(Walk {
                from: &[START],
                stop: &[*at],
                cut: &[],
            });
            let behind = |m: Node| !without[m] && !self.always(&self.next[*at], &[], m, &[]);
            let sets = |(w, a, _): &(Whose, Access, bool)| {
                behind(a.at) && self.from(v, *w, &a.fields).is_some_and(|p| p == asked)
            };
            behind(n) && self.stores.iter().any(sets)
        })
    }
}
