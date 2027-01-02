//! Function values kept in the locked value (`m.with((f) => f())`, `v.go()`; super module
//! docs). Such a function may have captured objects, which are parts of the value then, and a
//! promise its call makes (returned or left running) may use them after the lock is released.
//! Which function it is is not known where it is called, so every function of the program
//! with its type is considered: an async closure copies what it captured for each call, and a
//! named function captures nothing, so those are safe; a synchronous closure that captured
//! something able to hold an object and makes a promise is not. Those the callback made itself and keeps
//! in an object or a list of its own (`const ops = { add: () => …  }; ops.add();`) are asked beforehand
//! ([`promise_makers`]), as their bodies are out of the program's while the callback is checked.

use rustc_hash::{FxHashMap, FxHashSet};

use super::facts::Facts;
use super::regions::{crosses, Regions};
use super::stores::{stored_closures, unshared};
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::defs::{BodyState, FnKind};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind};
use crate::visit_ref;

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

/// The closures among `bodies` that are stored across the lock by what is known of the place (`o.in.f = () => { n++;
/// return v.id; }`): a copy is stored, and one of a closure that changes a variable from outside stops the program.
/// A call of a function of such a type is refused, as if it made a promise.
pub(super) fn put_across(cx: &mut Ctx, r: &Regions, bodies: &[(DefId, FnDef)]) -> Vec<DefId> {
    let mut stores = vec![];
    for (d, f) in bodies {
        visit_ref::exprs(&f.body.block, &mut |e| {
            let (into, values) = match &e.kind {
                E::Assign { place, value, .. } => match &place.kind {
                    E::Field { base, .. } | E::Index { base, .. } => {
                        (&**base, std::slice::from_ref(&**value))
                    }
                    _ => return,
                },
                E::Call { args, .. } if args.len() > 1 => (&args[0], &args[1..]),
                _ => return,
            };
            let mut closures = vec![];
            for x in values {
                let mut x = unshared(x);
                while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
                    x = unshared(inner);
                }
                stored_closures(x, &mut closures);
                // One made before, by the variable that has it.
                let named = place_root(x).and_then(|l| r.made_fns.get(&(*d, l)));
                closures.extend(named);
            }
            let own = closures.is_empty() || r.is_own_new(*d, into);
            if let (false, Some(root)) = (own, place_root(into)) {
                stores.push((r.get(*d, root), *d, values.to_vec(), closures));
            }
        });
    }
    let mut out = vec![];
    for (dest, d, values, closures) in stores {
        let bits = values.iter().fold(0, |b, x| b | r.mentions(cx, d, x));
        if crosses(dest, bits) {
            out.extend(closures);
        }
    }
    out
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
    let same = |cx: &Ctx, d: DefId| {
        let info = cx.fn_info(d);
        info.ret == ret
            && info.params.len() == params.len()
            && info.params.iter().zip(&params).all(|(p, t)| p.ty == *t)
    };
    // One that starts a timer and gives back nothing counts where the callback has a function of that type too: then
    // the one that is called may have gone through a variable or a list of the callback's.
    let timers = makers.keys().any(|&d| same(cx, d));
    candidates.into_iter().any(|d| {
        if !same(cx, d) {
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
                || (body(cx, called).into_iter().flatten()).any(|t| cx.holds_promise(t))
                || timers && starts_timer(cx, d))
    })
}

/// Does closure `d` call a function with an object, or a function, that may leave something running with it
/// (`setTimeout(() => { n.id++; }, 0)`, `later(n)`)?
fn starts_timer(cx: &mut Ctx, d: DefId) -> bool {
    let mut calls = vec![];
    if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call { callee, args } = &e.kind {
                let g = match callee {
                    Callee::Def(g, _) => Some(*g),
                    Callee::Intrinsic(_) => return,
                    _ => None,
                };
                calls.push((g, args.iter().map(|a| a.ty).collect::<Vec<TyId>>()));
            }
        });
    }
    let mut seen = FxHashSet::default();
    calls.into_iter().any(|(g, args)| {
        args.into_iter().any(|t| !cx.inert(t)) && g.is_none_or(|g| leaves_running(cx, g, &mut seen))
    })
}

/// May a call of `g` leave a promise running, by what it and the functions it calls by name call? One whose body isn't
/// known may.
fn leaves_running(cx: &mut Ctx, g: DefId, seen: &mut FxHashSet<DefId>) -> bool {
    let mut todo = vec![g];
    while let Some(g) = todo.pop() {
        if !seen.insert(g) {
            continue;
        }
        if seen.len() > 200 || cx.fn_info(g).is_async {
            return true;
        }
        let std = cx.scopes[cx.fn_info(g).module].is_std;
        let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
            return true;
        };
        let (mut types, mut unknown) = (vec![], false);
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call { callee, .. } = &e.kind {
                types.push(e.ty);
                match callee {
                    Callee::Def(g, _) => todo.push(*g),
                    Callee::Intrinsic(i) => unknown |= *i == Intrinsic::Spawn,
                    // (The library calls the functions it is given while it runs.)
                    _ => unknown |= !std,
                }
            }
        });
        if unknown || types.into_iter().any(|t| cx.holds_promise(t)) {
            return true;
        }
    }
    false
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
