//! The key orders the model that source generators see (`crate::generated::model`) counts, as lowering
//! will have them: those noted for a type's read-only twin and for the object types lowering
//! merges with it are its own.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind, TyOp};
use crate::types::map_children;

/// The entries `noted` (`Ctx::key_orders`), with those of each type's twin (`twin_of`) and of the types
/// alike it.
pub(crate) fn model_orders(
    cx: &Ctx,
    noted: &[(DefId, Vec<u32>)],
    twin_of: impl Fn(DefId) -> Option<DefId>,
) -> Vec<(DefId, Vec<u32>)> {
    let mut entries = noted.to_vec();
    entries.extend(crate::readonly::twin_orders(cx, noted, twin_of));
    alike_as_one(cx, &mut entries);
    entries
}

/// Notes each entry of `entries` for every object type alike the one it is noted for, its fields
/// the same: lowering merges those (`crate::union_layouts`).
fn alike_as_one(cx: &Ctx, entries: &mut Vec<(DefId, Vec<u32>)>) {
    if entries.is_empty() {
        return;
    }
    // Types alike have the same keys: only those that share theirs with one that has an order are
    // compared by what their fields are, which reads the types of the fields too.
    let mut by_keys: FxHashMap<Vec<(&str, bool)>, Vec<DefId>> = FxHashMap::default();
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        if let Some(a) = cx.adt(d).filter(|a| a.kind == AdtKind::Anon) {
            let keys = a.fields.iter().map(|f| (f.name.as_str(), f.optional));
            by_keys.entry(keys.collect()).or_default().push(d);
        }
    }
    let mut orders: FxHashMap<DefId, Vec<Vec<u32>>> = FxHashMap::default();
    for (d, o) in entries.iter() {
        let of = orders.entry(*d).or_default();
        if !of.contains(o) {
            of.push(o.clone());
        }
    }
    let mut shapes = Shapes::default();
    let mut more = vec![];
    for ds in by_keys.into_values() {
        if ds.len() < 2 || !ds.iter().any(|d| orders.contains_key(d)) {
            continue;
        }
        let mut alike: FxHashMap<u32, Vec<DefId>> = FxHashMap::default();
        for d in ds {
            if let Some(s) = shapes.object(cx, d) {
                alike.entry(s).or_default().push(d);
            }
        }
        for ds in alike.values().filter(|ds| ds.len() > 1) {
            // Each order once, however many of the types have it.
            let mut all: Vec<&Vec<u32>> = vec![];
            for o in ds.iter().filter_map(|d| orders.get(d)).flatten() {
                if !all.contains(&o) {
                    all.push(o);
                }
            }
            for d in ds {
                let own = orders.get(d);
                let new = all
                    .iter()
                    .filter(|o| own.is_none_or(|own| !own.contains(o)));
                more.extend(new.map(|o| (*d, (*o).clone())));
            }
        }
    }
    entries.extend(more);
}

/// Numbers for types that are equal for two that lowering lays out as one: a read-only type is its
/// twin, an object type is its fields, and what a function throws is left out. That is known only
/// once the program is checked (`() => void` written twice has an error-set variable each), after the
/// model is read. Two types that differ in it alone are no harm here: the order asked of an object
/// that has none of its own is its type's.
#[derive(Default)]
struct Shapes {
    next: u32,
    ids: FxHashMap<Shape, u32>,
    types: FxHashMap<TyId, u32>,
    /// `None` while its fields are numbered: a type that holds itself is alike no other.
    objects: FxHashMap<DefId, Option<u32>>,
}

#[derive(PartialEq, Eq, Hash)]
enum Shape {
    /// A type's kind, its components left out, and their numbers.
    Kind(TyKind, Vec<u32>),
    Union(Vec<u32>),
    /// The fields: name, type, whether it is optional and whether its presence is kept.
    Object(Vec<(String, u32, bool, bool)>),
}

impl Shapes {
    fn id(&mut self, s: Shape) -> u32 {
        if let Some(&id) = self.ids.get(&s) {
            return id;
        }
        let id = self.fresh();
        self.ids.insert(s, id);
        id
    }

    fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// The number of object type `d`; `None` for one that more than its fields tells apart.
    fn object(&mut self, cx: &Ctx, d: DefId) -> Option<u32> {
        if let Some(s) = self.objects.get(&d) {
            return *s;
        }
        let a = cx.adt(d)?;
        if a.kind != AdtKind::Anon || !a.generics.names.is_empty() {
            return None;
        }
        let fields: Vec<_> = (a.fields.iter())
            .map(|f| {
                let presence = crate::anon::has_presence(&cx.ty, a.kind, f);
                (f.name.to_string(), f.ty, f.optional, presence)
            })
            .collect();
        self.objects.insert(d, None);
        let fields = (fields.into_iter())
            .map(|(name, t, optional, presence)| (name, self.of(cx, t), optional, presence))
            .collect();
        let s = self.id(Shape::Object(fields));
        self.objects.insert(d, Some(s));
        Some(s)
    }

    fn of(&mut self, cx: &Ctx, t: TyId) -> u32 {
        if let Some(&s) = self.types.get(&t) {
            return s;
        }
        // A union that holds itself (`type J = number | J[]`) is alike no other.
        let own = self.fresh();
        self.types.insert(t, own);
        let members = (cx.union_def(t).filter(|(_, args)| args.is_empty()))
            .and_then(|(d, _)| cx.enum_info(d))
            .map(|e| e.variants.iter().flat_map(|v| v.payload.iter().copied()));
        let s = if let Some(members) = members.map(Iterator::collect::<Vec<_>>) {
            let mut ms: Vec<u32> = members.iter().map(|m| self.of(cx, *m)).collect();
            ms.sort_unstable();
            ms.dedup();
            self.id(Shape::Union(ms))
        } else {
            let mut kind = cx.ty.kind(t).clone();
            if let TyKind::Adt(d, args) = &mut kind {
                *d = crate::extra_keys::twin_of(cx, *d).unwrap_or(*d);
                if args.is_empty() {
                    if let Some(s) = self.object(cx, *d) {
                        self.types.insert(t, s);
                        return s;
                    }
                }
            }
            let never = cx.ty.never;
            match &mut kind {
                TyKind::FnPtr { throws, .. } => *throws = never,
                TyKind::Op(TyOp::ErrSite(_), _) => kind = TyKind::Never,
                _ => {}
            }
            let mut parts = vec![];
            let kind = map_children(&kind, &mut |x| {
                parts.push(x);
                never
            });
            let parts = parts.into_iter().map(|x| self.of(cx, x)).collect();
            self.id(Shape::Kind(kind, parts))
        };
        self.types.insert(t, s);
        s
    }
}
