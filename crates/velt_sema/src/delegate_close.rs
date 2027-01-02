//! The `finally` in which the loop of a `yield*` closes its generator (`body/for_iter.rs`
//! `delegate_closing`, `closing`) passes a `return` in the delegate's `finally` on to the outer
//! generator's close. Only `return(v)` through `any` can see that: a plain close, a drop or a
//! typed `return()` ends the same way with or without it. Which names the program calls through
//! `any` is known once every body is checked, so a program that calls no `return` through `any`
//! gets its loops back as they were built before: a sync loop without the `try`, an async one
//! closing with `await AsyncGeneratorReturn(g)` as a `Promise<void>`.
//!
//! The `try` of a sync loop also closes a delegate that others hold, which the drop of the loop's
//! own reference doesn't (`function* outer() { yield* held; }`). So every sync loop keeps it in
//! a program with a `yield*` of a generator that is a value, not a direct call: a close passes
//! through the others to that one (`Program::closes_delegates`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, Expr, ExprKind as E, Intrinsic as I, LocalId, Stmt, StmtKind as S};
use crate::visit::{self, VisitMut};

/// Undo the `yield*` closes (module docs) when `any_call_names` has no `return`. Gives
/// `Program::closes_delegates`.
pub(crate) fn finish(cx: &mut Ctx, any_call_names: &[String]) -> bool {
    let closes = std::mem::take(&mut cx.delegate_closes);
    if closes.is_empty() {
        return false;
    }
    let mut held = Held {
        closes: &closes,
        made: FxHashSet::default(),
        found: false,
    };
    for (_, d) in cx.defs.present_mut() {
        if let Some(Def::Fn(f)) = d {
            held.made.clear();
            visit::block(&mut f.body.block, &mut held);
        }
    }
    let held = held.found;
    if any_call_names.iter().any(|n| n == "return") {
        return held;
    }
    let unit = cx.ty.unit;
    let promise_unit = cx.ty.promise(unit);
    let mut v = Undo {
        closes: &closes,
        sync: !held,
        unit,
        promise_unit,
    };
    for (_, d) in cx.defs.present_mut() {
        if let Some(Def::Fn(f)) = d {
            visit::block(&mut f.body.block, &mut v);
        }
    }
    held
}

/// Finds a sync close whose generator is a value.
struct Held<'a> {
    closes: &'a FxHashMap<Span, bool>,
    /// The locals of a direct call's generator (`GeneratorEmbed`), each before its loop.
    made: FxHashSet<LocalId>,
    found: bool,
}

impl VisitMut for Held<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if matches!(
                init.kind,
                E::Call {
                    callee: Callee::Intrinsic(I::GeneratorEmbed),
                    ..
                }
            ) {
                self.made.insert(*local);
            }
            return;
        }
        if self.closes.get(&s.span) != Some(&false) {
            return;
        }
        if let Some(E::Local(g, _)) = sync_close(s).map(|g| &g.kind) {
            self.found |= !self.made.contains(g);
        }
    }
}

/// The generator `g` that `s`, the `try` of a sync `yield*`, closes in its `finally`: `if
/// (GeneratorClosing()) { if (GeneratorReturn(g) == 1) return; }`.
fn sync_close(s: &Stmt) -> Option<&Expr> {
    let S::Try {
        catch: None,
        finally: Some(fin),
        ..
    } = &s.kind
    else {
        return None;
    };
    let [Stmt {
        kind: S::If { then, .. },
        ..
    }] = &fin.stmts[..]
    else {
        return None;
    };
    let [Stmt {
        kind: S::If { cond, .. },
        ..
    }] = &then.stmts[..]
    else {
        return None;
    };
    let E::Binary { lhs, .. } = &cond.kind else {
        return None;
    };
    match &lhs.kind {
        E::Call {
            callee: Callee::Intrinsic(I::GeneratorReturn),
            args,
        } => args.first(),
        _ => None,
    }
}

struct Undo<'a> {
    closes: &'a FxHashMap<Span, bool>,
    /// The sync loops lose their `try`.
    sync: bool,
    unit: crate::hir::TyId,
    promise_unit: crate::hir::TyId,
}

impl VisitMut for Undo<'_> {
    fn stmt(&mut self, s: &mut Stmt) {
        let Some(&is_async) = self.closes.get(&s.span) else {
            return;
        };
        if !is_async {
            if self.sync && sync_close(s).is_some() {
                if let S::Try { body, .. } = &mut s.kind {
                    // The loop alone.
                    *s = body.stmts.remove(0);
                }
            }
            return;
        }
        let S::Try {
            body: _,
            catch: None,
            finally: Some(fin),
        } = &mut s.kind
        else {
            return;
        };
        let [Stmt {
            kind: S::If { cond, .. },
            ..
        }] = &mut fin.stmts[..]
        else {
            return;
        };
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
