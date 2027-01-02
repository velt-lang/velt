//! Function values kept in the locked value (`m.with((f) => f())`, `v.go()`; super module
//! docs). Such a function may have captured objects, which are parts of the value then, and a
//! promise its call makes (returned or left running) may use them after the lock is released.
//! Which function it is is not known where it is called, so every function of the program
//! with its type is considered: an async closure copies what it captured for each call, and a
//! named function captures nothing, so those are safe; a synchronous closure that captured
//! something able to hold an object and makes a promise is not. Those the callback made itself and keeps
//! in an object or a list of its own (`const ops = { add: () => …  }; ops.add();`) are asked beforehand
//! ([`promise_makers`]), as their bodies are out of the program's while the callback is checked.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::{BodyState, FnKind};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind};

/// Of each closure among `bodies`, those a callback is checked with: may its call make a promise from what it
/// captured?
pub(super) fn promise_makers(cx: &mut Ctx, bodies: &[(DefId, FnDef)]) -> FxHashMap<DefId, bool> {
    let makes = |(d, f): &(DefId, FnDef)| {
        let ret = cx.fn_info(*d).ret;
        let makes = holds_object(cx, captured(f))
            && (cx.holds_promise(ret) || called(f).into_iter().any(|t| cx.holds_promise(t)));
        (*d, makes)
    };
    bodies.iter().map(makes).collect()
}

/// May calling a function value of type `ty` make a promise from what the function captured? `makers`:
/// [`promise_makers`] of the callback that is checked.
pub(super) fn may_promise_captures(
    cx: &mut Ctx,
    ty: TyId,
    makers: &FxHashMap<DefId, bool>,
) -> bool {
    let TyKind::FnPtr { params, ret, .. } = cx.ty.kind(ty).clone() else {
        return false;
    };
    let candidates: Vec<DefId> = super::dispatch::program_fns(cx)
        .into_iter()
        .filter(|d| {
            let info = cx.fn_info(*d);
            info.kind == FnKind::Closure && info.state == BodyState::Done && !info.is_async
        })
        .collect();
    candidates.into_iter().any(|d| {
        let info = cx.fn_info(d);
        let same = info.ret == ret
            && info.params.len() == params.len()
            && info.params.iter().zip(&params).all(|(p, t)| p.ty == *t);
        if !same {
            return false;
        }
        // Read in place (a finished unit's closures, in a check by units, are never written).
        let body = |cx: &Ctx, of: fn(&FnDef) -> Vec<TyId>| match cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) => Some(of(f)),
            _ => None,
        };
        let Some(caps) = body(cx, captured) else {
            // One of the callback that is checked; of another that is out now, the worst.
            return makers.get(&d).copied().unwrap_or(true);
        };
        holds_object(cx, caps)
            && (cx.holds_promise(ret)
                || (body(cx, called).into_iter().flatten()).any(|t| cx.holds_promise(t)))
    })
}

/// The types of what closure `f` captured.
fn captured(f: &FnDef) -> Vec<TyId> {
    let inner = f.captures.iter().map(|k| k.inner.0 as usize);
    inner.map(|l| f.body.locals[l].ty).collect()
}

/// May a value of one of these types hold an object?
fn holds_object(cx: &mut Ctx, types: Vec<TyId>) -> bool {
    types.into_iter().any(|t| {
        (cx.is_shared_value(t) && !cx.is_string_value(t)) || super::regions::holds_shared(cx, t)
    })
}

/// The types of what the calls in the body of `f` give, but for those it spawns.
fn called(f: &FnDef) -> Vec<TyId> {
    let mut types = vec![];
    let mut spawned = vec![];
    crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Spawn),
            args,
        } => spawned.extend(args.first().map(|a| a.span)),
        E::Call { .. } | E::New { .. } if !spawned.contains(&e.span) => types.push(e.ty),
        _ => {}
    });
    types
}
