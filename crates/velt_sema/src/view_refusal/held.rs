//! The objects converted to `any` in a generic body (`function box<T>(x: T): any`, a detail given to
//! a `CustomEvent`): what a cast of such an `any` is of is known only where the body is
//! instantiated. Finding them is a walk over what the program holds, and a view costs a program
//! another round of the check, so they count only where the program could tell a copy
//! ([`Ctx::cast_told`]).

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Known, Uses};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The object types held as `any` that are none of `sources` (`Ctx::view_sources`).
    pub(super) fn held_sources(&mut self, sources: &[TyId]) -> Vec<TyId> {
        let mut seen: FxHashSet<TyId> = sources.iter().copied().collect();
        let mut out = vec![];
        for t in crate::any_iface_sites::held_objects::held_and_within(self) {
            let t = match self.ty.kind(t) {
                TyKind::Dyn(..) => self.literal_object(t),
                _ => Some(t),
            };
            let Some(t) = t.filter(|&t| seen.insert(t)) else {
                continue;
            };
            let object = self.is_object_type(t) || self.literal_struct(t) || self.view_class(t);
            if !object || self.has_type_params(t) || self.declared_by_std(t) {
                continue;
            }
            out.push(t);
        }
        out
    }

    /// The pairs of the objects `held` ([`Self::held_sources`]) and the types `casts` cast to, of
    /// values of the types `from`: those with a field of one name, found by it, as a program has many
    /// of both. One without would be a view only for a write that adds a field to the object: each
    /// object type held would keep room for it, for casts that are seldom of any of them.
    pub(super) fn held_pairs(
        &mut self,
        held: &[TyId],
        casts: &[TyId],
        from: &FxHashMap<TyId, Vec<Option<TyId>>>,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<(TyId, TyId)> {
        let mut named: FxHashMap<String, Vec<usize>> = FxHashMap::default();
        for (i, &s) in held.iter().enumerate() {
            for (name, ..) in known.fields_of(self, s).unwrap_or_default().iter() {
                match named.get_mut(name) {
                    Some(of) => of.push(i),
                    None => _ = named.insert(name.clone(), vec![i]),
                }
            }
        }
        let (mut out, mut made) = (vec![], FxHashMap::default());
        for &t in casts {
            let from = from.get(&t).map_or(&[][..], Vec::as_slice);
            let fields = known.fields_of(self, t).unwrap_or_default();
            let with = fields.iter().filter_map(|f| named.get(&f.0));
            let mut of: Vec<usize> = with.flatten().copied().collect();
            of.sort_unstable();
            of.dedup();
            for s in of.into_iter().map(|i| held[i]) {
                if self.held_told((s, t), uses, known)
                    && self.adding_pair((s, t), from, (&mut made, known)).is_none()
                {
                    out.push((s, t));
                }
            }
        }
        out
    }

    /// [`Self::cast_told`] of an object held of type `from`. One of a class without methods and
    /// accessors has no code of its own that could tell: only a write of a field it has.
    fn held_told(&mut self, (from, to): (TyId, TyId), uses: &Uses, known: &mut Known) -> bool {
        if !self.view_class(from) || self.class_has_code(from) {
            return self.cast_told(from, to, known);
        }
        let fields = known.fields_of(self, from).unwrap_or_default();
        self.object_impls.views.looked.contains(&to)
            || uses.names.contains("")
            || fields.iter().any(|f| uses.names.contains(&f.0))
    }

    /// Has class `t`, or one it inherits from, a method or an accessor?
    fn class_has_code(&mut self, t: TyId) -> bool {
        (self.class_chain(t).into_iter()).any(|c| {
            let class = self.class_of(c).and_then(|(d, _)| self.adt(d));
            class.is_none_or(|a| a.methods.values().any(|m| !m.is_static))
        })
    }
}
