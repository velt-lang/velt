//! The object types that are one with a type whose objects keep extra keys once lowered: lowering
//! makes the anonymous object types with the same fields one (velt_vir `Cx::canon`), and takes one
//! without type parameters for an instance of a generic one (`G<T>` at `T = number` is
//! `{ id: string; value: number }`, where the program has that). Each of them keeps such keys, or
//! the objects would lose them.

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The anonymous object types that can keep keys, by the names of their fields in order and whether
/// each may be left out.
pub(super) struct Alike {
    groups: FxHashMap<Names, Group>,
    shapes: Shapes,
}

type Names = Vec<(String, bool)>;

/// The number of each field's type ([`Shapes::of`]).
type Numbers = Vec<Option<u64>>;

enum Group {
    /// None of the types was asked for yet.
    Types(Vec<DefId>),
    /// The types without a type parameter in a field, by the numbers of their fields: those with
    /// the same ones are one type. Each is taken out once one of them keeps keys, so that hundreds
    /// of types with the same names aren't compared in pairs. And the others, compared one by one.
    Numbered {
        closed: FxHashMap<Numbers, Vec<DefId>>,
        open: Vec<(DefId, Numbers)>,
        /// The numbers of the closed ones asked for, and whether the type had no type parameters.
        asked: FxHashSet<(Numbers, bool)>,
    },
}

impl Alike {
    pub(super) fn new(cx: &mut Ctx) -> Alike {
        let mut groups: FxHashMap<Names, Vec<DefId>> = FxHashMap::default();
        for d in super::program_objects(cx) {
            if let Some(names) = names(cx, d) {
                groups.entry(names).or_default().push(d);
            }
        }
        groups.retain(|_, ds| ds.len() > 1);
        Alike {
            groups: (groups.into_iter())
                .map(|(n, ds)| (n, Group::Types(ds)))
                .collect(),
            shapes: Shapes::default(),
        }
    }

    /// The types that `d`, or an instance of it, may be lowered as, and that no type asked for
    /// before gave. One without type parameters is never lowered as an instance of a generic one.
    pub(super) fn of(&mut self, cx: &mut Ctx, d: DefId) -> Vec<DefId> {
        let Some(group) = names(cx, d).and_then(|n| self.groups.get_mut(&n)) else {
            return vec![];
        };
        if let Group::Types(ds) = group {
            let ds = std::mem::take(ds);
            *group = self.shapes.numbered(cx, ds);
        }
        let Group::Numbered {
            closed,
            open,
            asked,
        } = group
        else {
            return vec![];
        };
        let numbers = self.shapes.fields(cx, d);
        let generic = |cx: &Ctx, d: DefId| cx.adt(d).is_some_and(|a| !a.generics.names.is_empty());
        let concrete = !generic(cx, d);
        let alike = |cx: &mut Ctx, e: DefId, other: &Numbers| {
            crate::check_work::add_alike_types(1);
            let may = |(x, y): (&Option<u64>, &Option<u64>)| x.is_none() || y.is_none() || x == y;
            numbers.iter().zip(other).all(may)
                && same_fields(cx, (d, &[]), (e, &[]), &mut FxHashSet::default())
        };
        let mut out: Vec<DefId> = vec![];
        if numbers.iter().all(Option::is_some) {
            out.extend(closed.remove(&numbers).unwrap_or_default());
            // One of the same numbers was compared with the open ones already.
            if !asked.insert((numbers.clone(), concrete)) {
                out.retain(|&e| e != d);
                return out;
            }
        } else {
            closed.retain(|other, ds| {
                let one = alike(cx, ds[0], other);
                if one {
                    out.append(ds);
                }
                !one
            });
        }
        for (e, other) in open.iter() {
            if *e != d && !(concrete && generic(cx, *e)) && alike(cx, *e, other) {
                out.push(*e);
            }
        }
        out.retain(|&e| e != d);
        out
    }
}

/// Notes as the program's too (`Ctx::shared_shapes`) the object types of std's without type
/// parameters that an instance of a generic one of the program's is lowered as: `{ value: T }` at
/// `T = number` is std's `{ value: number }`, which the program writes nowhere. By units std's unit
/// has every such type, where a program alone rarely loads it.
pub(super) fn note_instances(cx: &mut Ctx) {
    let mut generic: FxHashMap<Vec<String>, Vec<DefId>> = FxHashMap::default();
    for d in super::program_objects(cx) {
        let Some(a) = cx.adt(d).filter(|a| !a.generics.names.is_empty()) else {
            continue;
        };
        let names = a.fields.iter().map(|f| f.name.clone()).collect();
        generic.entry(names).or_default().push(d);
    }
    if generic.is_empty() {
        return;
    }
    let of = |fields: &[crate::anon::ShapeField]| {
        let names: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
        generic.get(&names)
    };
    let std: Vec<(DefId, &Vec<DefId>)> = (cx.anon.iter())
        .filter_map(|(fields, &d)| Some((d, of(fields)?)))
        .filter(|(d, _)| crate::any_iface_sites::std_def(cx, *d))
        .collect();
    let root = cx.root;
    let mut found = vec![];
    for (d, generic) in std {
        let concrete = cx.adt(d).is_some_and(|a| a.generics.names.is_empty());
        let mut one = |g: &DefId| same_fields(cx, (*g, &[]), (d, &[]), &mut FxHashSet::default());
        if concrete && generic.iter().any(&mut one) {
            found.push(d);
        }
    }
    found.sort_unstable();
    for d in found {
        cx.note_shared_shape(d, root);
    }
}

fn names(cx: &mut Ctx, d: DefId) -> Option<Names> {
    let fields = cx.shape_fields(d, &[])?;
    Some(fields.into_iter().map(|(n, _, o)| (n, o)).collect())
}

/// How deep [`Shapes::of`] looks into a type: types that differ further in have one number.
const DEPTH: u32 = 6;

/// Numbers for types, equal for two that [`may_be_one`].
#[derive(Default)]
struct Shapes(FxHashMap<(TyId, u32), Option<u64>>);

impl Shapes {
    fn numbered(&mut self, cx: &mut Ctx, ds: Vec<DefId>) -> Group {
        let mut closed: FxHashMap<Numbers, Vec<DefId>> = FxHashMap::default();
        let mut open = vec![];
        for d in ds {
            let numbers = self.fields(cx, d);
            match numbers.iter().all(Option::is_some) {
                true => closed.entry(numbers).or_default().push(d),
                false => open.push((d, numbers)),
            }
        }
        Group::Numbered {
            closed,
            open,
            asked: FxHashSet::default(),
        }
    }

    fn fields(&mut self, cx: &mut Ctx, d: DefId) -> Numbers {
        let fields = cx.shape_fields(d, &[]).unwrap_or_default();
        (fields.into_iter())
            .map(|f| self.of(cx, f.1, DEPTH))
            .collect()
    }

    /// The number of `t`, looked into to `depth`; `None` where a type parameter is in it.
    fn of(&mut self, cx: &mut Ctx, t: TyId, depth: u32) -> Option<u64> {
        let t = cx.without_readonly(t);
        if let Some(&n) = self.0.get(&(t, depth)) {
            return n;
        }
        crate::check_work::add_alike_types(1);
        let n = self.number(cx, t, depth);
        self.0.insert((t, depth), n);
        n
    }

    fn number(&mut self, cx: &mut Ctx, t: TyId, depth: u32) -> Option<u64> {
        let mut h = FxHasher::default();
        let kind = cx.ty.kind(t).clone();
        if matches!(kind, TyKind::Param(_) | TyKind::Op(..)) {
            return None;
        }
        if depth == 0 {
            // A parameter further in is left to the comparison of the fields.
            return (!cx.has_type_params(t)).then_some(0);
        }
        let mut parts = vec![];
        match &kind {
            TyKind::Promise(x, _) => {
                "promise".hash(&mut h);
                parts.push(*x);
            }
            TyKind::FnPtr { params, .. } => ("function", params.len()).hash(&mut h),
            _ if cx.union_def(t).is_some() => "union".hash(&mut h),
            TyKind::Adt(d, args) => match cx.shape_fields(*d, args) {
                Some(fields) => {
                    for (name, ty, optional) in fields {
                        (name, optional).hash(&mut h);
                        parts.push(ty);
                    }
                }
                None => {
                    d.hash(&mut h);
                    parts.extend(args);
                }
            },
            k => {
                let (kind, own) = self::parts(cx, k);
                kind.hash(&mut h);
                parts = own;
            }
        }
        for p in parts {
            self.of(cx, p, depth - 1)?.hash(&mut h);
        }
        Some(h.finish())
    }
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
