//! Matching a type against a generic union (`Ctx::match_ty`): `Opt<T>`, `T | E`, `R | Promise<R>`.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// A member value against a generic union pattern (`{ kind: "some"; value: 5 }` for
    /// `Opt<T>`): the first member (a bare `T` member last) that matches binds the slots.
    pub(super) fn match_union_member(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        if let Some(done) = self.match_union_rest(pat, actual, slots) {
            return done;
        }
        if self.match_nullable_union(pat, actual, slots) {
            return true;
        }
        let mut members = self.union_members(pat).unwrap_or_default();
        members.sort_by_key(|m| matches!(self.ty.kind(*m), TyKind::Param(_)));
        // A union against a union (`{ ok: true; v: T } | { ok: false; e: string }` against the
        // same union at `T = i64`): every member of `actual` matches some member of `pat`.
        if let Some(actual_members) = self.union_members(actual) {
            let mut trial = slots.to_vec();
            let all = actual_members.iter().all(|a| {
                members.iter().any(|m| {
                    let mut t = trial.clone();
                    let ok = self.match_ty(*m, *a, &mut t);
                    if ok {
                        trial = t;
                    }
                    ok
                })
            });
            if all {
                slots.copy_from_slice(&trial);
                return true;
            }
        }
        for m in members {
            let mut trial = slots.to_vec();
            if self.match_ty(m, actual, &mut trial) {
                slots.copy_from_slice(&trial);
                return true;
            }
        }
        false
    }

    /// `void | Promise<void>` or `string | null | Promise<string | null>` against `R |
    /// Promise<R>`: `R` is what the member that names it inside (`Promise<R>`) gives, as in
    /// TypeScript, where a bare type parameter takes only what no other member does. `false`
    /// (nothing bound) when no such member matches a part of `actual`.
    fn match_nullable_union(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        let TyKind::Option(core, _) = *self.ty.kind(actual) else {
            return false;
        };
        let parts = self.union_members(core).unwrap_or_else(|| vec![core]);
        let (params, named): (Vec<TyId>, Vec<TyId>) = (self.union_members(pat).unwrap_or_default())
            .into_iter()
            .partition(|m| matches!(self.ty.kind(*m), TyKind::Param(_)));
        let [param] = params[..] else {
            return false;
        };
        for part in parts {
            for &m in &named {
                let mut trial = slots.to_vec();
                let ok = self.match_ty(m, part, &mut trial);
                let TyKind::Param(i) = *self.ty.kind(param) else {
                    continue;
                };
                let found = trial.get(i as usize).copied().flatten();
                // A program that keeps `void` members apart (`Ctx::void_members_kept`) has no
                // option for `R | Promise<R>` at `R = void`, so `R` is the whole value there.
                let apart = self.void_members_kept && found == Some(self.ty.unit);
                if ok && found.is_some() && !apart {
                    slots.copy_from_slice(&trial);
                    return true;
                }
            }
        }
        false
    }

    /// `T | E` against a union `A | E`: the members of `actual` that `pat` names itself (`E`)
    /// are matched away and the one type parameter takes the rest (`T = A`), as in TS.
    fn match_union_rest(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> Option<bool> {
        let actual_members = self.union_members(actual)?;
        let members = self.union_members(pat)?;
        let (params, fixed): (Vec<TyId>, Vec<TyId>) = members
            .into_iter()
            .partition(|m| matches!(self.ty.kind(*m), TyKind::Param(_)));
        let [param] = params.as_slice() else {
            return None;
        };
        let rest: Vec<TyId> = actual_members
            .iter()
            .copied()
            .filter(|a| !fixed.contains(a))
            .collect();
        if rest.is_empty() || rest.len() == actual_members.len() {
            return None;
        }
        let t = match rest.as_slice() {
            [one] => *one,
            _ => self.union_of(&rest, false, velt_common::Span::DUMMY),
        };
        Some(self.match_ty(*param, t, slots))
    }
}
