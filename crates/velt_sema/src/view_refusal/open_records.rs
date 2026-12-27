//! Views of a record of `any` ([`super`]): the objects of a value `JSON.parse` gives without a type
//! are such records, and so are the objects within them. A record that holds anything takes every
//! write, and a value it holds is read as a field's type in place, not copied, where that is a
//! primitive, an `any`, a function, a class's instance, an array, a record, a tuple, an object type
//! that fits in turn, or a union of these. An entry of another type is a `TypeError` where the field
//! is read.

use rustc_hash::FxHashSet;

use super::{Fit, Known};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::{holders::Holders, holds_by};

impl Ctx<'_> {
    /// The fields of object type `to` as entries of a record of `v`, an `any` or `unknown`
    /// (`Ctx::view_fits`), each with the pairs of the records within it; `None` where one doesn't
    /// fit.
    pub(super) fn open_record_fits(
        &mut self,
        v: TyId,
        to: TyId,
        known: &mut Known,
    ) -> Option<Vec<(String, TyId, Fit)>> {
        let mut out = vec![];
        for (name, want, _) in self.view_fields(to)? {
            let fit = match self.record_holds(v, want, true) {
                true => Fit::Checked(None),
                false => {
                    let mut parts = vec![];
                    if !self.open_parts(want, known, (&mut parts, &mut vec![])) {
                        return None;
                    }
                    Fit::Wide(parts)
                }
            };
            out.push((name, v, fit));
        }
        (!out.is_empty()).then_some(out)
    }

    /// Is a value a record of `any` holds read as a `want` in place (module docs)? The pairs of the
    /// records of `any` that may be in it and its object types, into `parts`. `seen`: the unions,
    /// arrays and records on the way, one of which may hold itself (`type Tree = string | Tree[]`).
    fn open_parts(
        &mut self,
        want: TyId,
        known: &mut Known,
        (parts, seen): (&mut Vec<(TyId, TyId)>, &mut Vec<TyId>),
    ) -> bool {
        // An optional field's own `T | null` has a nothing of its own.
        let mut core = self.view_core(want);
        while let Some(t) = self.ty.opt_payload(core) {
            core = t;
        }
        if seen.contains(&core) {
            return true;
        }
        seen.push(core);
        if let Some(members) = self.union_members(core) {
            return (members.into_iter()).all(|m| self.open_parts(m, known, (parts, seen)));
        }
        // A number held as an `any` is no `i32`: it would be converted.
        if matches!(self.ty.kind(core), TyKind::Int(_)) {
            return false;
        }
        if self.only_primitives(core) || self.dynamic(core).is_some() {
            return true;
        }
        if let Some((_, v)) = self.record_type_args(core) {
            return self.open_parts(v, known, (parts, seen));
        }
        match self.ty.kind(core).clone() {
            TyKind::FnPtr { .. } => return true,
            TyKind::Array(e) => return self.open_parts(e, known, (parts, seen)),
            TyKind::Tuple(es) => {
                return es
                    .into_iter()
                    .all(|e| self.open_parts(e, known, (parts, seen)))
            }
            _ => {}
        }
        if self.class_of(core).is_some() {
            return true;
        }
        if !self.view_object(core) {
            return false;
        }
        let records = known.records.get_or_insert_with(|| self.held_records());
        for r in records.clone() {
            let open = self
                .view_record(r)
                .is_some_and(|v| self.dynamic(v).is_some());
            if open && !parts.contains(&(r, core)) {
                parts.push((r, core));
            }
        }
        true
    }

    /// The pairs of `seen` are views. Adds to `pairs` those of the objects the program itself may
    /// have put into a record of `any` ([`Self::find_placed`]) and the types such a record gives its
    /// parts: each is a view where it fits, as at a cast. They are noted in `Known::within` too. The
    /// type of the cast itself, the pair `cast`, is one of them only where it holds itself: what else
    /// the program casts to it is none of the record's.
    pub(super) fn within_records(
        &mut self,
        cast: (TyId, TyId),
        seen: &[(TyId, TyId)],
        known: &mut Known,
        pairs: &mut Vec<(TyId, TyId)>,
    ) {
        for &(r, core) in seen {
            let open = self
                .view_record(r)
                .is_some_and(|v| self.dynamic(v).is_some());
            if !open || (r, core) == cast && !self.held_below(core, known) {
                continue;
            }
            if !known.parts.insert(core) {
                continue;
            }
            self.find_placed(known);
            for s in known.placed_in.clone().unwrap_or_default() {
                let fits = match self.view_record(s) {
                    Some(v) => self.dynamic(v).is_none() && self.typed_converts(v, core),
                    // (Of one type with it, an object is one of the type as it is.)
                    None => {
                        !self.one_type(s, core) && self.may_be(s, core) && self.converts(s, core)
                    }
                };
                if fits {
                    known.within.push((s, core));
                    pairs.push((s, core));
                }
            }
        }
    }

    /// Is object type `t`, which a record is cast to, in a field of itself (`{ next: Node | null }`)
    /// or of another such type? Each type is looked into once for all casts (`Known::below`).
    fn held_below(&mut self, t: TyId, known: &mut Known) -> bool {
        for f in self.view_fields(t).unwrap_or_default() {
            holds_by(self, f.1, &mut |_, _| false, &mut known.below);
        }
        known.below.contains(&t)
    }

    /// Those of `Known::within` that are no view of `accepted` and whose copy would lose something:
    /// the program writes to an object of the type, or to one within it, or compares one. None is
    /// made, and the conversion stops (`hir::ObjectViews::unkept`). What it writes through an `any`
    /// it reads again: each read of the part converts what the record holds then. An element of an
    /// array is put back after a write to a field of it, so a copy of one may be made.
    pub(super) fn unkept(
        &mut self,
        accepted: &FxHashSet<(TyId, TyId)>,
        known: &mut Known,
    ) -> Vec<(TyId, TyId)> {
        let mut out = std::mem::take(&mut known.within);
        out.retain(|p| !accepted.contains(p));
        if out.is_empty() {
            return out;
        }
        let (compared, elements) = {
            let views = &self.object_impls.views;
            (views.compared.clone(), views.elements.clone())
        };
        // One compared is seen as the array's own object, unlike what is within it.
        let mut within = Holders::default();
        let mut is = |_: &mut Ctx, t: TyId| compared.contains(&t);
        out.retain(|&(_, t)| {
            !elements.contains(&t)
                || (self.view_fields(t).unwrap_or_default().into_iter())
                    .any(|f| within.holds(self, f.1, &mut is))
        });
        let views = &self.object_impls.views;
        // (One to an element of no known type, `raw[0] = v`, is to none of the object's fields.)
        let elements = views.element_writes.iter().filter(|w| w.0.is_some());
        let writes: Vec<_> = (views.writes.iter().filter(|w| !w.2))
            .map(|(at, name, _)| (*at, name.clone()))
            .chain(elements.cloned())
            .collect();
        let mut told = Holders::default();
        out.retain(|&(_, t)| {
            within.holds(self, t, &mut is) || self.holds_written(t, &writes, &mut told)
        });
        out
    }

    /// The types of the objects and the records a record of `any` may hold: those of the values the
    /// program leaves as an `any` ([`Uses::placed`](super::Uses)), and of what is in them.
    fn find_placed(&mut self, known: &mut Known) {
        if known.placed_in.is_some() {
            return;
        }
        let sources: FxHashSet<TyId> = self.view_sources().into_iter().collect();
        let (mut out, mut seen) = (vec![], FxHashSet::default());
        let mut note = |cx: &mut Ctx, t: TyId| {
            if sources.contains(&t) || cx.view_record(t).is_some() {
                out.push(t);
            }
            false
        };
        for t in known.placed.clone() {
            holds_by(self, t, &mut note, &mut seen);
        }
        out.sort_unstable();
        out.dedup();
        known.placed_in = Some(out);
    }

    /// May an object of type `s`, which has each field `to` asks for, be converted to `to`: is no
    /// field a primitive of another type? Such a conversion stops.
    fn converts(&mut self, s: TyId, to: TyId) -> bool {
        let (Some(have), Some(want)) = (self.view_fields(s), self.view_fields(to)) else {
            return true;
        };
        want.into_iter().all(|(name, w, _)| {
            have.iter()
                .find(|h| h.0 == name)
                .is_none_or(|h| self.may_hold(h.1, w))
        })
    }

    /// The same of a record of values of type `v`, which may lack any entry.
    fn typed_converts(&mut self, v: TyId, to: TyId) -> bool {
        let want = self.view_fields(to).unwrap_or_default();
        want.into_iter()
            .all(|(_, w, optional)| optional || self.may_hold(v, w))
    }

    /// May a value of type `have` be one of type `want`? Not where one is a primitive and the other
    /// none, or one of another type.
    fn may_hold(&mut self, have: TyId, want: TyId) -> bool {
        let parts = |cx: &mut Self, t: TyId| {
            let mut core = t;
            while let Some(p) = cx.ty.opt_payload(core) {
                core = p;
            }
            cx.union_members(core).unwrap_or_else(|| vec![core])
        };
        if self.ty.nothing_of(have).is_some() && self.ty.nothing_of(want).is_some() {
            return true;
        }
        let (of, to) = (parts(self, have), parts(self, want));
        of.iter().any(|&h| {
            to.iter().any(|&w| {
                if self.dynamic(h).is_some() || self.dynamic(w).is_some() {
                    return true;
                }
                match (self.only_primitives(h), self.only_primitives(w)) {
                    (true, true) => {
                        self.one_type(h, w)
                            || self.holds_literals_of(h, w)
                            || self.holds_literals_of(w, h)
                    }
                    (h, w) => h == w,
                }
            })
        })
    }
}
