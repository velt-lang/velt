//! A generic union at known type arguments (`Ctx::canon`): the union of its members there, as if
//! written directly.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

impl Ctx<'_> {
    /// The canonical type of union def `d` applied to (canonical) `args`: the union of the
    /// substituted members, as if written directly (`A | B` at `A = B = string` is `string`, at
    /// `[i64, string]` the written `string | i64`). Only when every member is a plain type: a
    /// member that is itself a union or nullable would flatten into its parts, and lowering maps
    /// one generic variant onto one canonical variant (velt_vir `Cx::canon`, `union_variant`).
    /// A `never` member is none: `E | A` at `E = never` is `A`, also where `A` is a union or
    /// nullable. One that may be `undefined` stays a member, as beside any other `E`: `E | A | null`
    /// would hold both nothings in one value (#930).
    pub(crate) fn canon_union(&mut self, d: DefId, args: &[TyId], depth: u32) -> Option<TyId> {
        if args.is_empty() || args.iter().any(|a| self.ty.has_error(*a)) {
            return None;
        }
        let t = self.ty.intern(TyKind::Adt(d, args.to_vec()));
        self.union_def(t)?;
        let mut members: Vec<TyId> = self
            .union_members(t)?
            .into_iter()
            .map(|m| self.canon_depth(m, depth + 1))
            .collect();
        let named = members.len();
        members.retain(|m| *m != self.ty.never);
        match members[..] {
            [] => return Some(self.ty.never),
            [m] if named > 1 && !self.ty.nothing_of(m).is_some_and(|n| n.has_undefined()) => {
                return Some(m)
            }
            _ => {}
        }
        // A dynamic member (`T | Mod<T>` at `T = unknown`) keeps the union: written, it would
        // be that `unknown`, but lowering maps each generic variant onto one of the instance.
        if members.iter().any(|m| self.keeps_generic_union(*m)) {
            return None;
        }
        // Members that are one type for lowering (`crate::readonly`: a field-only interface `A`
        // and `{ a: number }`, `{ readonly a: number }` and `{ a: number }`) are one member, as
        // lowering deduplicates the erased members of the instance (velt_vir `Cx::canon_union`):
        // `T | A` at `T = { a: number }` is that object type, not a union of two variants
        // lowering reads as one (#1447).
        let mut cache = FxHashMap::default();
        let mut erased: Vec<TyId> = vec![];
        let mut kept: Vec<TyId> = vec![];
        // `R | Promise<R>` at `R = void` is the written `void | Promise<void>`: `union_of` makes a
        // `void` member the union's `undefined`. Of `void`s alone, it is `void`.
        let void = members.contains(&self.ty.unit);
        if void && members.iter().all(|m| *m == self.ty.unit) {
            return Some(self.ty.unit);
        }
        for m in members {
            let e = crate::readonly::erase_ty(&mut self.ty, &self.readonly_twins, &mut cache, m);
            if !erased.contains(&e) {
                erased.push(e);
                kept.push(m);
            }
        }
        let u = self.union_of(&kept, false, velt_common::Span::DUMMY);
        let u = match void {
            true => self.ty.void_union(u),
            false => u,
        };
        (u != t).then_some(u)
    }

    /// Does a generic union with member `m` at its type arguments keep its form there, `m` being
    /// more than one plain type of the union as written?
    pub(crate) fn keeps_generic_union(&self, m: TyId) -> bool {
        matches!(
            self.ty.kind(m),
            TyKind::Option(..) | TyKind::Never | TyKind::Error
        ) || self.union_def(m).is_some()
            || self.dynamic(m).is_some()
            || self.void_members_kept && m == self.ty.unit
    }

    /// `f` on the parts of generic union `t` that keeps its form at its type arguments
    /// (`Ctx::canon_union`): `R | R[]` at `R = (() => void) | null`, whose `null` is the member
    /// `R`'s. Its values are made in that form, so flattened into `(() => void) | … | null` it
    /// would be another type than theirs (#6769). `None` for another type.
    pub(crate) fn map_kept_union(
        &mut self,
        t: TyId,
        f: &mut dyn FnMut(&mut Self, TyId) -> TyId,
    ) -> Option<TyId> {
        let (d, args) = self.union_def(t).filter(|(_, args)| !args.is_empty())?;
        let members = self.union_members(t)?;
        if !members.iter().any(|m| self.keeps_generic_union(*m)) {
            return None;
        }
        let own: Vec<TyId> = (self.enum_info(d)?.variants.iter())
            .map(|v| v.payload[0])
            .collect();
        let mapped: Vec<TyId> = own.iter().map(|m| f(self, *m)).collect();
        let args: Vec<TyId> = args.iter().map(|a| f(self, *a)).collect();
        if mapped == own {
            return Some(self.ty.intern(TyKind::Adt(d, args)));
        }
        let generic = self.solved_union(&own, &mapped);
        Some(self.subst(generic, &args))
    }
}
