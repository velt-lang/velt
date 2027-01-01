//! What a dynamic value's class says to do with it, where many classes say the same.
//!
//! `String(v)`, `v + ""` and `v * 1` ask the class of the value in an `any` which of a few plans to
//! follow: "what its `toString()` returns", "its `valueOf()`, then
//! its `toString()`". The code of a plan is a few hundred lines and never names the class: it
//! calls the methods through the `any`. Written for each class it made `anyText` and its like
//! grow with the program, so the class only picks the number of its plan.

use rustc_hash::FxHashMap;

use velt_common::{Span, U128};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, PatKind as P, TyId};
use crate::hook_calls::Call;

impl FnCx<'_, '_> {
    /// `match (match (s) { InstanceOf(C) => <number of C's plan>, ..., _ => 0 }) { 1 =>
    /// body(<plan 1>, s), ..., _ => <fallback>(s) }` of type `ret`, over the classes that have a
    /// `plan` ([`Self::dynamic_class_match_where`] is the form whose code differs by class). A
    /// class with the plan of its nearest base that has one is found by the test for that base.
    pub(in crate::body::expr) fn dynamic_class_plans<K: PartialEq, R>(
        &mut self,
        s: hir::Expr,
        ret: TyId,
        fallback: impl FnOnce(ast::Expr) -> Call<R, ast::Expr>,
        mut plan: impl FnMut(&mut Self, DefId) -> Option<K>,
        mut body: impl FnMut(&mut Self, &K, ast::Expr) -> hir::Expr,
        span: Span,
    ) -> hir::Expr {
        self.dynamic_held(s, ret, span, |lw, held, read| {
            let mut plans: Vec<K> = vec![];
            let mut number_of: FxHashMap<DefId, usize> = FxHashMap::default();
            let classes = lw.dynamic_classes(|_, _| true);
            for &c in &classes {
                let Some(k) = plan(lw, c) else {
                    continue;
                };
                let n = plans.iter().position(|p| *p == k).unwrap_or_else(|| {
                    plans.push(k);
                    plans.len() - 1
                });
                number_of.insert(c, n);
            }
            let (sty, number) = (held.ty, lw.cx.ty.i64);
            let lit = |n: usize| hir::Lit::Int(U128::new(n as u128));
            let mut arms = vec![];
            for c in classes {
                let Some(&n) = number_of.get(&c) else {
                    continue;
                };
                if lw.nearest_base_in(c, &number_of) == Some(n) {
                    continue;
                }
                arms.push(hir::Arm {
                    pat: lw.pat(P::InstanceOf(c), sty, span),
                    guard: None,
                    body: lw.mk(H::Lit(lit(n + 1)), number, span),
                });
            }
            if arms.is_empty() {
                return fallback(read).check(lw, span);
            }
            arms.push(hir::Arm {
                pat: lw.pat(P::Wildcard, sty, span),
                guard: None,
                body: lw.mk(H::Lit(lit(0)), number, span),
            });
            let scrutinee = Box::new(held);
            let which = lw.mk(H::Match { scrutinee, arms }, number, span);
            let mut arms = vec![];
            for (i, k) in plans.iter().enumerate() {
                arms.push(hir::Arm {
                    pat: lw.pat(P::Lit(lit(i + 1)), number, span),
                    guard: None,
                    body: body(lw, k, read.clone()),
                });
            }
            arms.push(hir::Arm {
                pat: lw.pat(P::Wildcard, number, span),
                guard: None,
                body: fallback(read).check(lw, span),
            });
            let scrutinee = Box::new(which);
            lw.mk(H::Match { scrutinee, arms }, ret, span)
        })
    }

    /// The number of the nearest base of class `c` that has one.
    fn nearest_base_in(&self, c: DefId, number_of: &FxHashMap<DefId, usize>) -> Option<usize> {
        let base = |d| {
            let b = self.cx.adt(d)?.base?;
            self.cx.class_of(b).map(|(b, _)| b)
        };
        let mut cur = base(c);
        while let Some(d) = cur {
            if let Some(&n) = number_of.get(&d) {
                return Some(n);
            }
            cur = base(d);
        }
        None
    }
}
