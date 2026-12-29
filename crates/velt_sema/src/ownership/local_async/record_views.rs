//! Writes to an object through a record that is a view of it (`e as any as Record<string, unknown>`,
//! `throws::record_views`): the object's field gets the value, or its setter, by code that only
//! lowering calls, so the graph shows no call that gives it.

use rustc_hash::FxHashSet;

use crate::body::lazy_std::{holds_string_record_once, may_view_record};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

use super::graph::{Graph, Node};
use super::instances::instances;
use super::types;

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
    let stores = {
        let all = g.view_stores.clone();
        written(cx, g, all)
    };
    if stores.is_empty() || !g.writes_views && !may_be(cx, g) {
        return;
    }
    let fields: Vec<usize> = g.dyn_fields.values().copied().collect();
    for n in fields {
        g.srcs[n].extend(stores.iter().map(|&s| (s, None)));
    }
    g.view_values = stores;
}

/// The values that reach the stores in `stores` and may be in an object's field of a dynamic type.
/// Followed back through std's code, which has them from its callers, and through the parameters of
/// generic functions, to what gives them:
/// - a value made dynamic for the record it is written to counts, and one of a dynamic type;
/// - one of any other type doesn't: it was written to a record whose type says what it holds
///   (`Record<string, () => void>`);
/// - what the program reads as a dynamic value from where the graph shows no origin (`view[k] =
///   from[k]` of an `any`) may be any value made one, and so may what std copies into a record of
///   dynamic values (`Object.assign(view, o)`): the node [`any_value`] stands for both.
fn written(cx: &mut Ctx, g: &mut Graph, stores: Vec<usize>) -> Vec<usize> {
    let is_std = |cx: &Ctx, d: DefId| cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_std);
    let (mut out, mut work, mut seen) = (vec![], stores, FxHashSet::default());
    let mut any = false;
    let (mut origins, mut params) = (vec![], vec![]);
    while let Some(n) = work.pop() {
        if !seen.insert(n) {
            continue;
        }
        let (std, passed) = match g.nodes[n] {
            Node::Local(d, l) => (is_std(cx, d), super::graph::is_param(cx, d, l)),
            Node::Ret(d) => (is_std(cx, d), false),
            Node::Dyn(k) => (is_std(cx, g.dynamic[k as usize].owner), false),
            Node::Conv(_) => (true, false),
            _ => (false, false),
        };
        origins.extend(g.origins.get(&n).into_iter().flatten().copied());
        any |= std && g.fills_records && (g.opaque[n] || g.std_opaque[n]);
        let ty = g.tys[n];
        let open = types::mentions_param(cx, ty);
        if std || open && passed && !g.srcs[n].is_empty() {
            work.extend(g.srcs[n].iter().map(|&(m, _)| m));
        } else if let (true, Node::Local(d, _) | Node::Ret(d)) = (open, g.nodes[n]) {
            // A literal passed for it has no node: the calls say what it is.
            params.push((n, d, ty));
        } else if open || matches!(g.nodes[n], Node::Dyn(_)) || types::mentions_dynamic(cx, ty) {
            out.push(n);
        }
    }
    // A type parameter's value is one of a dynamic type where a call gives it that.
    let mut dynamic = |d: DefId, t: TyId| {
        let types = instances(cx, g, d, t);
        (types.into_iter()).any(|t| types::mentions_dynamic(cx, t) || types::mentions_param(cx, t))
    };
    any |= origins.into_iter().any(|(d, t)| dynamic(d, t));
    params.retain(|&(_, d, t)| dynamic(d, t));
    out.extend(params.into_iter().map(|(n, ..)| n));
    if any {
        out.extend(any_value(cx, g));
    }
    out.sort_unstable();
    out
}

/// A node for a value of a dynamic type that the graph can't trace.
fn any_value(cx: &Ctx, g: &mut Graph) -> Option<usize> {
    let ty = g.tys.iter().copied().find(|&t| types::is_dynamic(cx, t))?;
    Some(g.untraced_node(ty))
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
