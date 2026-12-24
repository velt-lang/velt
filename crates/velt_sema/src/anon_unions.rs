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
    pub(crate) fn canon_union(&mut self, d: DefId, args: &[TyId], depth: u32) -> Option<TyId> {
        if args.is_empty() || args.iter().any(|a| self.ty.has_error(*a)) {
            return None;
        }
        let t = self.ty.intern(TyKind::Adt(d, args.to_vec()));
        self.union_def(t)?;
        let members: Vec<TyId> = self
            .union_members(t)?
            .into_iter()
            .map(|m| self.canon_depth(m, depth + 1))
            .collect();
        let plain = |cx: &Self, m: TyId| {
            !matches!(
                cx.ty.kind(m),
                TyKind::Option(..) | TyKind::Never | TyKind::Error
            ) && cx.union_def(m).is_none()
        };
        // A dynamic member (`T | Mod<T>` at `T = unknown`) keeps the union: written, it would
        // be that `unknown`, but lowering maps each generic variant onto one of the instance.
        if !members
            .iter()
            .all(|m| plain(self, *m) && self.dynamic(*m).is_none())
        {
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
        if void && self.void_members_kept {
            return None;
        }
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
}
