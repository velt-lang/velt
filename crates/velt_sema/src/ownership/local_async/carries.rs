//! Which values can take a function to another task ([`functions`]). What a task is given is
//! followed back to where it came from, and a value read out of an `any` came from everything the
//! program keeps in one: only a value that can hold a function is worth following. An object of
//! numbers, texts and lists of them holds none, whatever lies beside it in the `any`.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

use super::graph::Graph;
use super::types;

/// The classes below each class (`types::subclass_map`).
type Below = FxHashMap<DefId, Vec<DefId>>;

/// Per node of the graph: can a value of its type hold a function?
pub(super) fn functions(cx: &mut Ctx, g: &Graph, below: &Below) -> Vec<bool> {
    let mut known = FxHashMap::default();
    (g.tys.iter())
        .map(|&t| {
            *known.entry(t).or_insert_with(|| {
                // (The first asks nothing of the fields, and answers for most types.)
                types::carries_fn(cx, t) && holds(cx, t, below, &mut FxHashSet::default())
            })
        })
        .collect()
}

/// Can a value of type `t` hold a function, in a field of an object or of one of its subclasses
/// too? std's objects can (some keep what they are given in memory of their own), but for a
/// record and a set, which hold what their types say.
fn holds(cx: &mut Ctx, t: TyId, below: &Below, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    let parts = match cx.ty.kind(t).clone() {
        TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) | TyKind::Option(..) => {
            crate::types::contents(cx.ty.kind(t))
        }
        TyKind::Adt(d, args) => {
            let std = match &cx.info[d.0 as usize] {
                DefInfo::Adt(a) => cx.scopes[a.module].is_std,
                _ => false,
            };
            let plain = |n: &str| cx.prelude_adt(n) == Some(d);
            if std && !plain("Record") && !plain("Set") {
                return true;
            }
            let subs = below.get(&d).map(Vec::as_slice).unwrap_or(&[]);
            let mut parts = match std {
                true => vec![],
                false => types::adt_parts_below(cx, d, &args, subs),
            };
            parts.extend(args);
            parts
        }
        _ => return types::carries_fn(cx, t),
    };
    types::is_dynamic(cx, t) || parts.into_iter().any(|p| holds(cx, p, below, seen))
}
