//! Writes to an object through a record that is a view of it (`e as any as Record<string, unknown>`,
//! `throws::record_views`): the object's field gets the value, or its setter, by code that only
//! lowering calls, so the graph shows no call that gives it.

use rustc_hash::FxHashSet;

use crate::body::lazy_std::{holds_string_record_once, may_view_record};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

use super::graph::{Graph, Node};

/// Is function `name` one of std's that write to the object a record is a view of?
pub(super) fn is_write(name: &str) -> bool {
    [
        velt_common::std_hook!(record_view_set_one),
        velt_common::std_hook!(record_view_set_rest),
        velt_common::std_hook!(record_view_set_rest_or_throw),
    ]
    .contains(&name)
}

/// In a program that may see an object as a record, each value it writes to a record may be in any
/// field of a dynamic type, an error's `cause` too. (One written to a member of an `any` is counted by
/// its name: `graph::fields::finish`.)
pub(super) fn count_writes(cx: &mut Ctx, g: &mut Graph) {
    let stores = written(cx, g, g.view_stores.clone());
    if stores.is_empty() || !g.writes_views && !may_be(cx, g) {
        return;
    }
    let fields: Vec<usize> = g.dyn_fields.values().copied().collect();
    for n in fields {
        g.srcs[n].extend(stores.iter().map(|&s| (s, None)));
    }
    g.view_values = stores;
}

/// The values that reach the stores in `stores` from the program's code: std's writes to a record
/// have theirs from their callers. What std itself copies into one (`Object.assign(record, o)`) may be
/// anything, in a program that calls what does.
fn written(cx: &Ctx, g: &Graph, stores: Vec<usize>) -> Vec<usize> {
    let in_std = |n: usize| match g.nodes[n] {
        Node::Local(d, _) | Node::Ret(d) => {
            cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_std)
        }
        Node::Dyn(k) => {
            let owner = g.dynamic[k as usize].owner;
            cx.try_fn(owner).is_some_and(|i| cx.scopes[i.module].is_std)
        }
        Node::Conv(_) => true,
        _ => false,
    };
    let (mut out, mut work, mut seen) = (vec![], stores, FxHashSet::default());
    while let Some(n) = work.pop() {
        if !seen.insert(n) {
            continue;
        }
        // What the program gives from where the graph shows no origin, which a local of std's own
        // that is no parameter never is.
        let own = matches!(g.nodes[n], Node::Local(d, l) if !super::graph::is_param(cx, d, l));
        let unknown = g.opaque[n] && !own;
        let copied = g.fills_records && (g.opaque[n] || g.std_opaque[n]);
        if !in_std(n) || unknown || copied {
            out.push(n);
        } else {
            work.extend(g.srcs[n].iter().map(|&(m, _)| m));
        }
    }
    out.sort_unstable();
    out
}

/// Does the program's code convert an `any` to a type that holds a record, or to one of a type
/// parameter that may be such a type, or give a function that takes one to an `any`?
fn may_be(cx: &mut Ctx, g: &Graph) -> bool {
    let to: Vec<TyId> = g.from_any.iter().copied().collect();
    if to.iter().any(|&t| holds_string_record_once(cx, t)) {
        return true;
    }
    let own = |cx: &Ctx, d: DefId| cx.try_fn(d).is_some_and(|i| !cx.scopes[i.module].is_std);
    let held: FxHashSet<TyId> = (g.dynamic.iter())
        .filter(|d| own(cx, d.owner))
        .map(|d| d.from)
        .collect();
    let generic = (to.iter().chain(&held)).any(|&t| cx.ty.mentions_param(t));
    may_view_record(cx, generic, held.into_iter().collect())
}
