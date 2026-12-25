//! The key orders the model that source generators see (`crate::generated::model`) counts, as lowering
//! will have them: those noted for a type's read-only twin and for the object types lowering
//! merges with it are its own.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId};

/// The entries of `Ctx::key_orders`, with those of each type's twin (`twin_of`) and of the types
/// alike it.
pub(crate) fn model_orders(
    cx: &Ctx,
    twin_of: impl Fn(DefId) -> Option<DefId>,
) -> Vec<(DefId, Vec<u32>)> {
    let mut entries = cx.key_orders.clone();
    entries.extend(crate::readonly::twin_orders(cx, twin_of));
    alike_as_one(cx, &mut entries);
    entries
}

/// Notes each entry of `entries` for every object type alike the one it is noted for, its fields
/// the same: lowering merges those (`crate::union_layouts`).
fn alike_as_one(cx: &Ctx, entries: &mut Vec<(DefId, Vec<u32>)>) {
    let shape = |d: DefId| {
        let a = cx.adt(d)?;
        let plain = a.kind == AdtKind::Anon && a.generics.names.is_empty();
        let fields = a.fields.iter().map(|f| {
            let presence = crate::anon::has_presence(&cx.ty, a.kind, f);
            (f.name.as_str(), f.ty, f.optional, presence)
        });
        plain.then(|| fields.collect::<Vec<_>>())
    };
    if entries.is_empty() {
        return;
    }
    let mut alike: FxHashMap<_, Vec<DefId>> = FxHashMap::default();
    let types = crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT);
    for d in types.into_iter().map(|i| DefId(i as u32)) {
        if let Some(s) = shape(d) {
            alike.entry(s).or_default().push(d);
        }
    }
    let mut others: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for ds in alike.values().filter(|ds| ds.len() > 1) {
        for &d in ds {
            let rest = ds.iter().copied().filter(|x| *x != d);
            others.insert(d, rest.collect());
        }
    }
    let more: Vec<_> = (entries.iter())
        .flat_map(|(d, o)| {
            let to = others.get(d).into_iter().flatten();
            to.map(move |x| (*x, o.clone()))
        })
        .collect();
    entries.extend(more);
}
