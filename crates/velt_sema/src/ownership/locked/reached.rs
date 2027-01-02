//! What the variables of a lock's callback, and of the closures it calls, reach: the sets that its checks go by.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::{kept, regions, stores, summary, taken_in};
use crate::ctx::Ctx;
use crate::hir::{DefId, FnDef, LocalId};

/// What the function values of some bodies may be: where that is known, the named functions and the closures.
type Values<'a> = (
    &'a FxHashSet<Span>,
    &'a FxHashMap<Span, Vec<DefId>>,
    &'a FxHashMap<Span, Vec<DefId>>,
);

/// A callback, what it takes along, whether it is a `read`'s (and of which kind), and whether containers of both
/// sides are its own.
type At<'a> = (DefId, &'a FxHashSet<LocalId>, Option<bool>, bool);

/// What the variables of a callback's `bodies` reach, with the caller's objects copied where they go into an object
/// made there (`taken_in`), and the changes that a copy of such an object misses.
pub(super) fn with_taken(
    cx: &mut Ctx,
    s: &summary::Summaries,
    at: At,
    bodies: &mut [(DefId, FnDef)],
    values: Values,
) -> (regions::Regions, Vec<taken_in::Lost>) {
    let mut r = reached(cx, s, at, bodies, values, &[]);
    let (mut taken, mut lost) = taken_in::find(cx, &r, s, bodies);
    while !taken.is_empty() {
        r = reached(cx, s, at, bodies, values, &taken);
        if !taken_in::drop_others(&r, &mut taken) {
            break;
        }
        if taken.is_empty() {
            r = reached(cx, s, at, bodies, values, &[]);
        }
    }
    lost.retain(|(k, ..)| r.get(k.0, k.1) & regions::OUT != 0);
    (r, lost)
}

/// What they reach, where the values at `taken` are copied.
fn reached(
    cx: &mut Ctx,
    s: &summary::Summaries,
    (c, moved, read, own): At,
    bodies: &mut [(DefId, FnDef)],
    (resolved, named, closures): Values,
    taken: &[(regions::Key, Span)],
) -> regions::Regions {
    let mut r = regions::Regions::new(c, bodies, moved);
    r.sums = s.sums.clone();
    r.taken = taken.iter().map(|t| t.1).collect();
    r.promise_makers = kept::promise_makers(cx, bodies);
    r.read = read;
    if read.is_some() {
        let value = bodies.iter().find(|(d, _)| *d == c).and_then(|(_, f)| {
            let n = f.captures.len();
            f.params.get(n).map(|p| p.ty)
        });
        if let Some(t) = value {
            let mut tys = FxHashSet::default();
            r.lock_opaque = regions::lock_types(cx, t, &mut tys);
            r.lock_tys = tys;
        }
    }
    r.resolved = resolved.clone();
    (r.named, r.closures) = (named.clone(), closures.clone());
    r.note_results(bodies);
    if own {
        r.find_own_new(cx, bodies);
    }
    r.find_only_called(bodies);
    stores::grow(cx, &mut r, s, bodies);
    for n in kept::put_across(cx, &r, bodies) {
        r.promise_makers.insert(n, true);
    }
    r
}
