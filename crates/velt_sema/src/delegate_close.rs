//! The `finally` in which the loop of a `yield*` closes its generator (`body/for_iter.rs`
//! `delegate_closing`, `closing`) passes a `return` in the delegate's `finally` on to the outer
//! generator's close. Only `return(v)` through `any` can see that: a plain close, a drop or a
//! typed `return()` ends the same way with or without it. Which names the program calls through
//! `any` is known once every body is checked, so a program that calls no `return` through `any`
//! gets its loops back as they were built before: a sync loop without the `try`, an async one
//! closing with `await AsyncGeneratorReturn(g)` as a `Promise<void>`.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Def, ExprKind as E, Stmt, StmtKind as S};
use crate::visit::{self, VisitMut};

/// Undo the `yield*` closes (module docs) when `any_call_names` has no `return`.
pub(crate) fn finish(cx: &mut Ctx, any_call_names: &[String]) {
    let closes = std::mem::take(&mut cx.delegate_closes);
    if closes.is_empty() || any_call_names.iter().any(|n| n == "return") {
        return;
    }
    let unit = cx.ty.unit;
    let promise_unit = cx.ty.promise(unit);
    let mut v = Undo {
        closes: &closes,
        unit,
        promise_unit,
    };
    for d in cx.defs.iter_mut() {
        if let Some(Def::Fn(f)) = d {
            visit::block(&mut f.body.block, &mut v);
        }
    }
}

struct Undo<'a> {
    closes: &'a rustc_hash::FxHashMap<Span, bool>,
    unit: crate::hir::TyId,
    promise_unit: crate::hir::TyId,
}

impl VisitMut for Undo<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        let Some(&is_async) = self.closes.get(&s.span) else {
            return;
        };
        let S::Try {
            body,
            catch: None,
            finally: Some(fin),
        } = &mut s.kind
        else {
            return;
        };
        let (
            [_],
            [Stmt {
                kind: S::If { cond, .. },
                ..
            }],
        ) = (&body.stmts[..], &mut fin.stmts[..])
        else {
            return;
        };
        if !is_async {
            // `if (GeneratorReturn(g) == 1) return;`: the loop alone.
            if matches!(cond.kind, E::Binary { .. }) {
                *s = body.stmts.remove(0);
            }
            return;
        }
        // `if (await AsyncGeneratorReturn(g)) return;` (a `Promise<bool>`): the plain awaited
        // close (a `Promise<void>`).
        let E::Await(call) = &cond.kind else {
            return;
        };
        let mut call = call.as_ref().clone();
        call.ty = self.promise_unit;
        let awaited = crate::hir::Expr {
            kind: E::Await(Box::new(call)),
            ty: self.unit,
            span: cond.span,
        };
        fin.stmts[0] = Stmt {
            kind: S::Expr(awaited),
            span: fin.stmts[0].span,
        };
    }
}
