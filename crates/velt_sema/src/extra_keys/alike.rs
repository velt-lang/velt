//! The object types that are one with a type whose objects keep extra keys once lowered: lowering
//! makes the anonymous object types with the same fields one (velt_vir `Cx::canon`), and takes one
//! without type parameters for an instance of a generic one (`G<T>` at `T = number` is
//! `{ id: string; value: number }`, where the program has that). Each of them keeps such keys, or
//! the objects would lose them.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The anonymous object types that can keep keys, by the names of their fields in order, and
/// whether each may be left out.
pub(super) struct Alike(FxHashMap<Vec<(String, bool)>, Vec<DefId>>);

impl Alike {
    pub(super) fn new(cx: &mut Ctx) -> Alike {
        let mut out: FxHashMap<Vec<(String, bool)>, Vec<DefId>> = FxHashMap::default();
        for d in super::program_objects(cx) {
            if let Some(names) = names(cx, d) {
                out.entry(names).or_default().push(d);
            }
        }
        out.retain(|_, ds| ds.len() > 1);
        Alike(out)
    }

    /// The types that `d`, or an instance of it, may be lowered as, `d` aside. One without type
    /// parameters is never lowered as an instance of a generic one.
    pub(super) fn of(&self, cx: &mut Ctx, d: DefId) -> Vec<DefId> {
        let Some(ds) = names(cx, d).and_then(|n| self.0.get(&n)) else {
            return vec![];
        };
        let generic = |cx: &Ctx, d: DefId| cx.adt(d).is_some_and(|a| !a.generics.names.is_empty());
        let concrete = !generic(cx, d);
        (ds.iter().copied())
            .filter(|&e| {
                e != d
                    && !(concrete && generic(cx, e))
                    && same_fields(cx, (d, &[]), (e, &[]), &mut FxHashSet::default())
            })
            .collect()
    }
}

fn names(cx: &mut Ctx, d: DefId) -> Option<Vec<(String, bool)>> {
    let fields = cx.shape_fields(d, &[])?;
    Some(fields.into_iter().map(|(n, _, o)| (n, o)).collect())
}

/// Have the object types `a` and `b`, each a definition and its type arguments, the same fields,
/// whatever type parameters stand for?
fn same_fields(
    cx: &mut Ctx,
    a: (DefId, &[TyId]),
    b: (DefId, &[TyId]),
    seen: &mut FxHashSet<(TyId, TyId)>,
) -> bool {
    let (Some(x), Some(y)) = (cx.shape_fields(a.0, a.1), cx.shape_fields(b.0, b.1)) else {
        return false;
    };
    x.len() == y.len()
        && (x.into_iter().zip(y))
            .all(|(x, y)| (x.0, x.2) == (y.0, y.2) && may_be_one(cx, x.1, y.1, seen))
}

/// May `a` and `b` be one type, whatever type parameters stand for? `seen`: the pairs compared
/// (recursive types).
fn may_be_one(cx: &mut Ctx, a: TyId, b: TyId, seen: &mut FxHashSet<(TyId, TyId)>) -> bool {
    let (a, b) = (cx.without_readonly(a), cx.without_readonly(b));
    if a == b || !seen.insert((a, b)) {
        return true;
    }
    match (cx.ty.kind(a).clone(), cx.ty.kind(b).clone()) {
        (TyKind::Param(_) | TyKind::Op(..), _) | (_, TyKind::Param(_) | TyKind::Op(..)) => true,
        (TyKind::Promise(x, _), TyKind::Promise(y, _)) => may_be_one(cx, x, y, seen),
        // What they take and throw is left aside: a slot more costs little.
        (TyKind::FnPtr { params: x, .. }, TyKind::FnPtr { params: y, .. }) => x.len() == y.len(),
        (TyKind::Adt(d, x), TyKind::Adt(e, y)) if d != e => {
            (cx.union_def(a).is_some() && cx.union_def(b).is_some())
                || same_fields(cx, (d, &x), (e, &y), seen)
        }
        (x, y) => {
            let (x, xs) = parts(cx, &x);
            let (y, ys) = parts(cx, &y);
            x == y && (xs.into_iter().zip(ys)).all(|(x, y)| may_be_one(cx, x, y, seen))
        }
    }
}

/// The type `k` without the types it is made of, and those.
fn parts(cx: &Ctx, k: &TyKind) -> (TyKind, Vec<TyId>) {
    let (never, mut out) = (cx.ty.never, vec![]);
    let k = crate::types::map_children(k, &mut |t| {
        out.push(t);
        never
    });
    (k, out)
}
