//! Which generic async functions take a promise out of a value of a type parameter's type
//! (`body/expr/param_promise.rs`): what it rejects with is an `any`, which only an instance whose
//! type can hold a promise ever meets. `there<T>(work: () => T): Promise<T, Error>` used as
//! `there<i64>` rejects with an `Error` alone, also in a program whose calls through `any` throw.
//!
//! A check counts the places its seeds name (`FnTypeSeeds::held_in`), and notes the others
//! (`FnSites::held_params`). After inference those an instance can hold a promise at are looked for,
//! only where calls through `any` throw, and the program is checked again with them.

use crate::ctx::Ctx;
use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::hir::{Callee, Def, Expr, ExprKind, Intrinsic, TyId, TyKind};

impl Ctx<'_> {
    /// After inference: a check that left a promise held in a type parameter's value uncounted, of
    /// a program with an instance that can hold one there, is made again with it (module docs).
    pub(crate) fn note_held_params(&mut self) {
        let s = &self.fn_sites;
        if s.held_params.is_empty() {
            return;
        }
        if super::common::common().types {
            return self.settle_held_params();
        }
        let s = &self.fn_sites;
        if s.is_last() || s.found.any_calls_off {
            return;
        }
        if !self.any_calls_flagged() && !s.found.any_calls_throw {
            return;
        }
        let noted = s.held_params.clone();
        let may = &mut |cx: &mut Ctx, t| cx.may_hold_promise(t);
        let held = crate::any_iface_sites::instantiated_at(self, &noted, may);
        if !held.is_empty() {
            self.fn_sites.found.held_in.extend(held);
            self.fn_sites.grew = true;
            crate::timings::mark("mark: a promise held in a type parameter's value");
        }
    }

    /// With one error type for all what such a promise rejects with is known: an `await` of it throws,
    /// at the places an instance can hold one. The others lose their test and what is done with the
    /// promise, which would make each instance of the function one that throws.
    fn settle_held_params(&mut self) {
        let mut unheld = self.fn_sites.held_params.clone();
        let may = &mut |cx: &mut Ctx, t| cx.may_hold_promise(t);
        let held = crate::any_iface_sites::instantiated_at(self, &unheld, may);
        unheld.retain(|at| !held.contains(at));
        self.throwing_ops.extend(held);
        if unheld.is_empty() {
            return;
        }
        for d in self.unit_fns() {
            let i = d.0 as usize;
            // Read first: a body opened to write is one of the table's own from then on
            // (`DefTable::share`), and hardly one has such a test.
            let Some(Def::Fn(f)) = &self.defs[i] else {
                continue;
            };
            let mut tests = false;
            crate::visit_ref::exprs(&f.body.block, &mut |e| {
                tests |= without_test(e, &unheld).is_some();
            });
            if !tests {
                continue;
            }
            let Some(Def::Fn(f)) = &mut self.defs[i] else {
                continue;
            };
            crate::visit::exprs_mut(&mut f.body.block, &mut |e| {
                while let Some(value) = without_test(e, &unheld).cloned() {
                    *e = value;
                }
            });
        }
    }

    /// Can a value of type `t`, one without type parameters, hold a promise: is it dynamic, a
    /// promise, a union with one of these, or not known?
    fn may_hold_promise(&mut self, t: TyId) -> bool {
        let t = self.ty.core(t).unwrap_or(t);
        if let Some(members) = self.union_members(t) {
            return members.into_iter().any(|m| self.may_hold_promise(m));
        }
        let unknown = t == self.ty.error;
        unknown || self.dynamic(t).is_some() || matches!(self.ty.kind(t), TyKind::Promise(..))
    }
}

/// The value of `test ? … : value`, the test of a type parameter's value for a promise
/// (`body/expr/param_promise.rs`), where that is at one of the places `at`.
fn without_test<'e>(e: &'e Expr, at: &FxHashSet<Span>) -> Option<&'e Expr> {
    let ExprKind::If { cond, els, .. } = &e.kind else {
        return None;
    };
    let asks = matches!(&cond.kind, ExprKind::Call {
        callee: Callee::Intrinsic(Intrinsic::AnyIsPromise),
        args,
    } if args.len() == 2);
    (asks && e.span == cond.span && at.contains(&e.span)).then_some(&**els)
}
