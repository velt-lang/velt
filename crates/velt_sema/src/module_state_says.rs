//! What the lock checks go by, for a reload that leaves them out (`crate::kept_checks`): what each
//! function says of locks, and all that runs below their callbacks.

use std::hash::Hash;

use rustc_hash::{FxHashMap, FxHashSet};

use super::facts::{Facts, FactsOf};
use super::locked_props;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as E, TyKind};
use crate::ownership::locked::hidden::Hidden;
use crate::units::codec::content_of;

/// What function `d` says that the lock checks go by wherever they look, beside what they find below a
/// callback (`crate::kept_checks`): each thing as a number, whose highest bits are the place in
/// [`OF_LOCKS`] of what it is about, in order.
///
/// Where it takes a lock and which functions it makes or gives to others is `d`'s own. The rest is
/// what the program as a whole does: the same said by another function is the same number.
pub(crate) fn says_of_locks(cx: &mut Ctx, d: DefId) -> Box<[u64]> {
    let assigned = crate::assigned_fields::assigned_in(cx, d);
    let Some(hir::Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return Box::default();
    };
    let mut said = vec![];
    let mut say = |about: u64, what: &dyn Fn(&mut rustc_hash::FxHasher)| {
        let mut h = rustc_hash::FxHasher::default();
        what(&mut h);
        said.push(about << 61 | std::hash::Hasher::finish(&h) >> 3);
    };
    let std = cx.modules[cx.fn_info(d).module].is_std;
    let hidden = Hidden::default();
    let mut v = FactsOf::new(cx, std, &hidden);
    crate::visit_ref::block(&f.body.block, &mut v);
    v.withs.iter().for_each(|w| {
        say(0, &|h| (d, content_of(w)).hash(h));
    });
    v.callbacks.iter().for_each(|c| say(0, &|h| (d, c).hash(h)));
    v.facts
        .made
        .iter()
        .for_each(|c| say(1, &|h| (d, c).hash(h)));
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let hir::Callee::Def(g, _) = callee else {
            return;
        };
        for (i, a) in args.iter().enumerate() {
            let given = match (&a.kind, cx.ty.kind(a.ty)) {
                (E::Closure(c) | E::FnRef(c, _), _) | (_, TyKind::Closure(c)) => Some(*c),
                (_, TyKind::FnPtr { .. }) => None,
                _ => continue,
            };
            say(1, &|h| (d, g, i, given).hash(h));
        }
    });
    v.given
        .each(&mut |field, f| say(2, &|h| (field, f).hash(h)));
    v.uses.each_view(&mut |t| say(3, &|h| t.hash(h)));
    // A conversion in a generic function is one to what it is called with.
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        let (g, with) = match &e.kind {
            E::Call {
                callee: hir::Callee::Def(g, with),
                ..
            }
            | E::FnRef(g, with) => (*g, with),
            E::New { def, .. } | E::AdtLit { def, .. } => match cx.ty.kind(e.ty) {
                TyKind::Adt(_, with) => (*def, with),
                _ => return,
            },
            _ => return,
        };
        let module = match &cx.info[g.0 as usize] {
            DefInfo::Fn(f) => f.module,
            DefInfo::Adt(a) => a.module,
            _ => return,
        };
        if !with.is_empty() && !cx.modules[module].is_std {
            say(3, &|h| (g, with).hash(h));
        }
    });
    v.proxies.each(&mut |a, b| say(4, &|h| (a, b).hash(h)));
    assigned.iter().for_each(|t| say(5, &|h| t.hash(h)));
    said.sort_unstable();
    said.dedup();
    said.into()
}

/// What [`says_of_locks`] tells of a function.
pub(crate) const OF_LOCKS: [&str; 6] = [
    "where it takes a lock",
    "the functions it makes or gives to others",
    "the functions it stores in fields",
    "the types it converts an `any` to",
    "what it converts to `any` or another type",
    "the object types whose fields it writes",
];

/// Everything below the callbacks of the program's locks and the functions C calls: the bodies `facts`
/// lead to from them, by name or not.
pub(super) fn below_locks(
    cx: &Ctx,
    facts: &FxHashMap<DefId, Facts>,
    dispatch: &locked_props::Dispatch,
    callbacks: &[DefId],
) -> FxHashSet<DefId> {
    let mut todo: Vec<DefId> = callbacks.to_vec();
    todo.extend(cx.c_exports.iter().map(|e| e.def));
    todo.extend(cx.c_thunks.iter().map(|t| t.0));
    todo.extend(cx.any_thread_callbacks.iter().map(|c| c.0));
    let mut below = FxHashSet::default();
    while let Some(d) = todo.pop() {
        if !below.insert(d) {
            continue;
        }
        if let Some(f) = facts.get(&d) {
            todo.extend(&f.edges);
            todo.extend(&f.made);
            let slots = f.slots.iter();
            todo.extend(slots.flat_map(|&(i, k)| dispatch.iface_methods(cx, i, k)));
        }
    }
    below
}
