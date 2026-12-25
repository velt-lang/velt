//! What the closures of a body put in its variables, for [`super::changes`]: of `app.each((a) => {
//! kept = a; }); kept!.n++;`, that `kept` is what `app` holds.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{DefId, ExprKind as E, FnDef, LocalId};
use crate::ownership::local_closures::walk;

use super::changes::{Memo, Root, Roots};
use super::events::Event;
use super::reach::{plain, reached_locals, reaches, sharing, Bind, Binds};
use super::settled::{body, give_back};
use super::worker_callbacks::only_stores;

/// The variables of closure `kf`, made in a body whose variables reach the roots as `taint` says,
/// that reach one when it runs: what it captured, and its parameters when it is given to a call
/// with an argument that reaches root `passed`.
pub(super) fn closure_roots(
    cx: &mut Ctx,
    kf: &FnDef,
    taint: &Roots,
    passed: Option<&Root>,
    memo: &mut Memo,
) -> Roots {
    let mut roots: Roots = (kf.captures.iter())
        .filter_map(|c| taint.get(&c.outer).map(|&r| (c.inner, r)))
        .collect();
    if let Some(&r) = passed {
        for p in kf.params.iter().skip(kf.captures.len()) {
            // Handed what the argument holds, or a value of the callback's own.
            let ty = kf.body.locals[p.local.0 as usize].ty;
            if let Some(direct) = super::passed::handed(cx, r.ty, ty, memo) {
                roots.entry(p.local).or_insert((r, direct));
            }
        }
    }
    roots
}

/// The variables of a body, whose `events` are given, that its closures put a root in
/// ([`put_out`]). `params`: as for [`changes`].
pub(super) fn put_by_closures(
    cx: &mut Ctx,
    events: &[Event],
    taint: &Roots,
    params: &FxHashMap<DefId, Root>,
    memo: &mut Memo,
) -> Roots {
    let mut out = Roots::default();
    let mut passed = params.clone();
    for ev in events {
        match ev {
            Event::Call(callee, args, _) => {
                if only_stores(cx, callee) || !args.iter().any(|a| matches!(a.kind, E::Closure(_)))
                {
                    continue;
                }
                let from = args.iter().find_map(|a| match a.kind {
                    E::Closure(_) => None,
                    _ => reaches(cx, a, taint, memo),
                });
                for a in args {
                    if let (E::Closure(k), Some((r, _))) = (&a.kind, from) {
                        passed.entry(*k).or_insert(r);
                    }
                }
            }
            Event::Closure(k) => {
                let Some(kf) = body(cx, *k, memo) else {
                    continue;
                };
                let roots = closure_roots(cx, &kf, taint, passed.get(k), memo);
                give_back(cx, *k, kf, memo);
                out.extend(put_out(cx, *k, &roots, memo));
            }
            _ => {}
        }
    }
    out
}

/// What closure `k` of a body puts in the variables it captured, by the names of the body: what it
/// was given of a root (`app.each((a) => { kept = a; })`), or had captured. `reached`: its own
/// variables that hold one when it is called.
fn put_out(cx: &mut Ctx, k: DefId, reached: &Roots, memo: &mut Memo) -> Roots {
    let mut out = Roots::default();
    if reached.is_empty() {
        return out;
    }
    let Some(f) = body(cx, k, memo) else {
        return out;
    };
    let mut binds = vec![];
    walk::block(&f.body.block, &mut Binds(&mut binds, cx));
    let captured = |l: &LocalId| f.captures.iter().find(|c| c.inner == *l).map(|c| c.outer);
    // Only one that puts something there is looked into.
    if binds
        .iter()
        .any(|b| b.0.iter().any(|l| captured(l).is_some()))
    {
        let mut taint = reached_locals(cx, &f, reached, memo);
        loop {
            let before = out.len();
            for (locals, from, bind) in &binds {
                for l in locals {
                    let Some(outer) = captured(l).filter(|_| !taint.contains_key(l)) else {
                        continue;
                    };
                    let t = f.body.locals[l.0 as usize].ty;
                    if plain(cx, t) || sharing(cx, t) {
                        continue;
                    }
                    if let Some((r, direct)) = reaches(cx, from, &taint, memo) {
                        let direct = direct && !matches!(bind, Bind::Held);
                        out.insert(outer, (r, direct));
                        taint.insert(*l, (r, direct));
                    }
                }
            }
            for c in &f.captures {
                if let Some(&r) = taint
                    .get(&c.inner)
                    .filter(|_| !reached.contains_key(&c.inner))
                {
                    out.insert(c.outer, r);
                }
            }
            if out.len() == before {
                break;
            }
        }
    }
    give_back(cx, k, f, memo);
    out
}
