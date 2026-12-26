//! Which frozen objects a write through an interface may reach (`object_views::check_frozen`,
//! `object_views::check_frozen_dynamic`). `x.f = v` of an `x: I` (or of a type parameter bounded
//! by `I`) calls the setter slot of whatever implementation the value carries, and an object
//! type's setter writes its field with no frozen mark tested. The value can be an object of type
//! `T` only where `T` has an implementation (`Program::impls`) of `I`, of an interface extending
//! `I`, or of an interface whose values are converted to `I`. A conversion makes the
//! implementation it needs: `T` assigned, passed or cast to the interface (an object literal, a
//! class without `implements`), or a type argument for a parameter bounded by it. A dynamic value
//! converted to `I` becomes one through its own type's implementation too, and is a `TypeError`
//! for a type with none (velt_vir `any_iface.rs`). An implementation for a type with type
//! parameters may be one for `T`: there the write may reach the object.

use std::collections::hash_map::Entry;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::freezable::one_object;
use crate::hir::{DefId, TyId, TyKind};
use crate::object_copies::holders::Holders;

/// The interfaces an object of each type may be seen as.
#[derive(Default)]
pub(crate) struct Reach {
    known: FxHashMap<TyId, Vec<DefId>>,
}

impl Reach {
    /// May a write through interface `iface` reach an object of type `ft` (or of a type sharing
    /// its storage, `freezable::one_object`)?
    pub(crate) fn reaches(&mut self, cx: &mut Ctx, ft: TyId, iface: DefId) -> bool {
        let found = match self.known.entry(ft) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(ifaces_of(cx, ft)),
        };
        found
            .iter()
            .any(|&j| j == iface || cx.iface_extends_def(j, iface, 0))
    }
}

/// The interfaces an object of type `ft` may be seen as: those it (or a type holding it, or a
/// generic type) implements, closed over conversions between interface values.
fn ifaces_of(cx: &mut Ctx, ft: TyId) -> Vec<DefId> {
    let mut found: Vec<DefId> = vec![];
    let impls: Vec<(TyId, DefId)> = (cx.impls.iter().filter(|i| cx.has_impl(i)))
        .map(|i| (i.ty, i.iface))
        .collect();
    let mut holders = Holders::default();
    for (t, i) in impls {
        if found.contains(&i) {
            continue;
        }
        // An implementation for a type holding `ft` (a wrapper's) or a type parameter (a generic
        // one's, which may be instantiated with `ft`) may write it.
        let mut is = |cx: &mut Ctx, x: TyId| {
            matches!(cx.ty.kind(x), TyKind::Param(_)) || one_object(cx, x, ft)
        };
        if holders.holds(cx, t, &mut is) {
            found.push(i);
        }
    }
    // A value of one interface (or of one extending it) converted to another keeps its
    // implementation.
    let pairs: Vec<(DefId, DefId)> = (cx.synth_ifaces.upcasts.iter())
        .chain(&cx.synth_ifaces.bound_upcasts)
        .copied()
        .collect();
    let mut i = 0;
    while i < found.len() {
        let a = found[i];
        let to = (pairs.iter())
            .filter(|p| p.0 == a || cx.iface_extends_def(a, p.0, 0))
            .map(|p| p.1)
            .collect::<Vec<DefId>>();
        for b in to {
            if !found.contains(&b) {
                found.push(b);
            }
        }
        i += 1;
    }
    found
}
