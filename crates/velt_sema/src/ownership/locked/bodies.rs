//! The bodies checked with a `with` callback, and the functions whose summaries those checks may
//! read.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::{callbacks, values};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, TyKind};
use crate::visit::{self, VisitMut};

/// Callback `c`, every closure made in it, and every closure a function value it calls (or
/// passes to a call) may be (`values`), recursively, taken out of `cx`; with the spans of the
/// function values resolved (to closures that are not async, and named functions) and the
/// named functions of each.
pub(super) type Bodies = (
    Vec<(DefId, FnDef)>,
    FxHashSet<Span>,
    FxHashMap<Span, Vec<DefId>>,
);

pub(super) fn take_bodies(cx: &mut Ctx, res: &mut values::Resolver, c: DefId) -> Bodies {
    let mut seen: Vec<DefId> = vec![];
    let mut resolved = FxHashSet::default();
    let mut named: FxHashMap<Span, Vec<DefId>> = FxHashMap::default();
    let mut todo = vec![c];
    while let Some(d) = todo.pop() {
        if seen.contains(&d) {
            continue;
        }
        seen.push(d);
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut found = FnValues {
            cx,
            closures: vec![],
            values: vec![],
        };
        visit::block(&mut f.body.block, &mut found);
        let FnValues {
            closures, values, ..
        } = found;
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        todo.extend(closures);
        for v in values {
            let Some(cs) = res.expr(cx, d, &v) else {
                continue;
            };
            let (closures, fns): (Vec<DefId>, Vec<DefId>) = cs
                .into_iter()
                .partition(|&n| cx.fn_info(n).kind == crate::defs::FnKind::Closure);
            if closures.iter().all(|&n| !cx.fn_info(n).is_async) {
                resolved.insert(v.span);
                todo.extend(closures);
                named.insert(v.span, fns);
            }
        }
    }
    let mut bodies = vec![];
    for d in seen {
        if let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() {
            bodies.push((d, f));
        }
    }
    (bodies, resolved, named)
}

/// The functions whose summaries the checks of `found`'s callbacks may read: the callbacks, the
/// bodies checked with each ([`take_bodies`]) and the named functions their function values
/// resolve to. What those call by name, give as a value or may run through a dispatched call is
/// added as the summaries are made (`dispatch::Dispatch::reach`). Not the candidates of an opaque
/// callback (`candidates.rs`): every named function with the callback's parameter types, even one
/// only ever called directly, so a program with one summarizes every function
/// ([`super::check_locked`]).
pub(super) fn asked(
    cx: &mut Ctx,
    res: &mut values::Resolver,
    found: &callbacks::Found,
) -> FxHashSet<DefId> {
    let mut out: FxHashSet<DefId> = found.named.iter().map(|n| n.0).collect();
    let mut seen = FxHashSet::default();
    for &(c, _) in &found.callbacks {
        if !seen.insert(c) {
            continue;
        }
        let (bodies, _, named) = take_bodies(cx, res, c);
        for (d, f) in bodies {
            cx.defs[d.0 as usize] = Some(Def::Fn(f));
            out.insert(d);
        }
        out.extend(named.into_values().flatten());
    }
    out
}

/// The closures made in a body, and the function values it calls or passes to a call.
struct FnValues<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    closures: Vec<DefId>,
    values: Vec<Expr>,
}

impl VisitMut for FnValues<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Closure(n) => self.closures.push(*n),
            E::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    self.values.push((**c).clone());
                }
                for a in args {
                    let fn_typed = matches!(
                        self.cx.ty.kind(a.ty),
                        TyKind::FnPtr { .. } | TyKind::Closure(_)
                    );
                    if fn_typed && !matches!(a.kind, E::Closure(_)) {
                        self.values.push(a.clone());
                    }
                }
            }
            _ => {}
        }
    }
}
