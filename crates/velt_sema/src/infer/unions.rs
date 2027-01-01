//! Matching a type against a generic union (`Ctx::match_ty`): `Opt<T>`, `T | E`, `R | Promise<R>`.

use crate::ctx::Ctx;
use crate::hir::{Nothing, TyId, TyKind};
use crate::infer::Matching;

impl Ctx<'_> {
    /// What `p` of `p | n` is matched with, of the `a | m` there is. A bare type parameter takes the `null`
    /// of an argument that the pattern doesn't name, as in TypeScript (`R` of an `R | undefined` is
    /// `string | null` for a `string | null | undefined`). For an expected type it is `a` alone, which
    /// says most of what an argument is to give, and the whole is noted: an argument may give nothing
    /// too (`body::expr::arrow_result_core`). No `undefined` beside a `null` of the pattern, which
    /// generic code can't tell apart (`undefined_args`).
    pub(super) fn beside_nothing(
        &mut self,
        (p, n): (TyId, Nothing),
        (a, m): (TyId, Nothing),
    ) -> TyId {
        let TyKind::Param(k) = *self.ty.kind(p) else {
            // `R | Promise<R> | undefined`: the `null` is the bare `R`'s.
            let members = self.union_members(p).unwrap_or_default();
            let takes = (members.iter()).any(|m| matches!(self.ty.kind(*m), TyKind::Param(_)));
            let null = n == Nothing::Undefined && m.has_null();
            return match takes && null && matches!(self.matching_context, Matching::No) {
                true => self.ty.option_of(a, Nothing::Null),
                false => a,
            };
        };
        let may = match n.has_null() {
            true => m.has_null().then_some(Nothing::Null),
            false => Some(m),
        };
        match &self.matching_context {
            Matching::No if n == Nothing::Undefined && m.has_null() => {
                self.ty.option_of(a, Nothing::Null)
            }
            Matching::Context(_) => {
                let whole = may.map(|may| (k, self.ty.option_of(a, may)));
                if let Matching::Context(noted) = &mut self.matching_context {
                    noted.extend(whole);
                }
                a
            }
            _ => a,
        }
    }

    /// A member value against a generic union pattern (`{ kind: "some"; value: 5 }` for
    /// `Opt<T>`): the first member (a bare `T` member last) that matches binds the slots.
    pub(super) fn match_union_member(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        if matches!(self.matching_context, Matching::Untold(_))
            && self.leave_open(pat, actual, slots)
        {
            return true;
        }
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
            let all = (actual_members.iter()).all(|a| self.match_one_of(&members, *a, &mut trial));
            if all {
                slots.copy_from_slice(&trial);
                return true;
            }
        }
        self.match_one_of(&members, actual, slots)
    }

    /// `A | B` where `string | number` is expected, and nothing says what `A` and `B` are: which of
    /// them is the string is for the arguments to say, so both stay open (#7040), noted with the
    /// members they are of. False (nothing bound) where at most one is open.
    fn leave_open(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) -> bool {
        let (Some(mut rest), Some(members)) = (self.union_members(actual), self.union_members(pat))
        else {
            return false;
        };
        let (params, typed): (Vec<TyId>, Vec<TyId>) =
            (members.into_iter()).partition(|m| matches!(self.ty.kind(*m), TyKind::Param(_)));
        if params.len() < 2 {
            return false;
        }
        let mut trial = slots.to_vec();
        rest.retain(|a| !self.match_one_of(&typed, *a, &mut trial));
        let mut open = vec![];
        for p in params {
            let TyKind::Param(k) = *self.ty.kind(p) else {
                continue;
            };
            match trial.get(k as usize) {
                Some(None) => open.push(k),
                Some(Some(t)) => {
                    let of = self.union_members(*t).unwrap_or_else(|| vec![*t]);
                    rest.retain(|r| !of.contains(r));
                }
                None => {}
            }
        }
        if open.len() < 2 {
            return false;
        }
        slots.copy_from_slice(&trial);
        if let Matching::Untold(noted) = &mut self.matching_context {
            noted.extend(open.into_iter().map(|k| (k, rest.clone())));
        }
        true
    }

    /// `actual` against the first of `members` (bare type parameters last) that matches, which
    /// binds the slots. A promise is one of `T | Promise<T>` by its value also when it rejects
    /// with other errors than are written there: TypeScript's promises have no error type, so `T`
    /// is the value and never the promise.
    fn match_one_of(&mut self, members: &[TyId], actual: TyId, slots: &mut [Option<TyId>]) -> bool {
        let bare = (members.iter())
            .position(|m| matches!(self.ty.kind(*m), TyKind::Param(_)))
            .unwrap_or(members.len());
        let (typed, params) = members.split_at(bare);
        let promise = |cx: &Self, t: TyId| match cx.ty.kind(t) {
            TyKind::Promise(v, _) => Some(*v),
            _ => None,
        };
        let mut pairs: Vec<(TyId, TyId)> = typed.iter().map(|m| (*m, actual)).collect();
        if let Some(value) = promise(self, actual) {
            pairs.extend((typed.iter()).filter_map(|m| Some((promise(self, *m)?, value))));
        }
        pairs.extend(params.iter().map(|m| (*m, actual)));
        for (pat, value) in pairs {
            let mut trial = slots.to_vec();
            if self.match_ty(pat, value, &mut trial) {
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
                if ok && found.is_some() {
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
