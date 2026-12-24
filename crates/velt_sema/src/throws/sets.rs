//! Error types as sets: a function's (or `try` block's) error type is the canonical union of
//! everything it can throw (`crate::unions`), so `A | B` and `B | A` are one type; `None` (or
//! `never`) is the empty set.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The thrown types `t` stands for: its members when it is a union (also a non-canonical
    /// one produced by substituting a union into a generic union), nothing for `never`.
    pub(crate) fn error_members(&mut self, t: TyId) -> Vec<TyId> {
        if let Some(ms) = self.error_member_memo.get(&t) {
            return ms.clone();
        }
        let mut out = vec![];
        self.collect_error_members(t, &mut out, 0);
        self.error_member_memo.insert(t, out.clone());
        out
    }

    fn collect_error_members(&mut self, t: TyId, out: &mut Vec<TyId>, depth: u32) {
        if t == self.ty.never || depth > 32 {
            return;
        }
        // `E | null` is `E` and `null`: sets of thrown values stay flat.
        if let TyKind::Option(p, n) = *self.ty.kind(t) {
            if p != self.ty.never {
                self.collect_error_members(p, out, depth + 1);
                let null = self.ty.intern(TyKind::Option(self.ty.never, n));
                if !out.contains(&null) {
                    out.push(null);
                }
                return;
            }
        }
        match self.union_members(t) {
            Some(ms) => {
                for m in ms {
                    self.collect_error_members(m, out, depth + 1);
                }
            }
            None if !out.contains(&t) => out.push(t),
            None => {}
        }
    }

    /// The canonical error type of a set of thrown types (`None`: nothing is thrown). `void`
    /// throws nothing: written as an error type it is reported where it is written (`throws
    /// void`, `Promise<T, void>`), and substituted for a type parameter it drops out.
    pub(crate) fn error_union(&mut self, members: &[TyId]) -> Option<TyId> {
        // One error type, canonical already or canonicalized before (inference does it often).
        if let [t] = members {
            if let Some(&r) = self.canon_errors.get(t) {
                return r;
            }
            let r = self.error_union_of(members);
            self.canon_errors.insert(*t, r);
            if let Some(r) = r {
                self.canon_errors.insert(r, Some(r));
            }
            return r;
        }
        self.error_union_of(members)
    }

    fn error_union_of(&mut self, members: &[TyId]) -> Option<TyId> {
        let mut flat = vec![];
        let mut seen = FxHashSet::default();
        for &m in members {
            for x in self.error_members(m) {
                if x != self.ty.unit && seen.insert(x) {
                    flat.push(x);
                }
            }
        }
        if flat.is_empty() {
            return None;
        }
        // `null` and `undefined` and nothing else can't form a type yet: any thrown value.
        let nothings =
            |cx: &Self, t: TyId| matches!(cx.ty.kind(t), TyKind::Option(p, _) if *p == cx.ty.never);
        let kinds: Vec<_> = (flat.iter())
            .filter_map(|t| match self.ty.kind(*t) {
                TyKind::Option(p, n) if *p == self.ty.never => Some(*n),
                _ => None,
            })
            .collect();
        if flat.iter().all(|t| nothings(self, *t)) && kinds.windows(2).any(|w| w[0] != w[1]) {
            if let Some(defs) = self.any {
                return Some(self.ty.intern(TyKind::Dyn(defs.unknown, vec![])));
            }
        }
        // A thrown enum's member stays apart from a thrown string or number: `catch` tests for each.
        Some(self.union_keeping_enums(&flat))
    }

    /// Canonical form of an optional error type (`Some(never)` → `None`).
    pub(crate) fn canon_error(&mut self, t: Option<TyId>) -> Option<TyId> {
        t.and_then(|t| self.error_union(&[t]))
    }

    /// `a ∪ b`.
    pub(crate) fn join_errors(&mut self, a: Option<TyId>, b: Option<TyId>) -> Option<TyId> {
        let ms: Vec<TyId> = a.into_iter().chain(b).collect();
        self.error_union(&ms)
    }

    /// The first member of `t` that `bound` does not allow (a member is allowed by an equal
    /// bound member, or by a base class of it: the error value is upcast).
    pub(crate) fn error_outside(&mut self, bound: Option<TyId>, t: Option<TyId>) -> Option<TyId> {
        if let Some(&r) = self.error_outside_memo.get(&(bound, t)) {
            return r;
        }
        let r = self.error_outside_of(bound, t);
        self.error_outside_memo.insert((bound, t), r);
        r
    }

    fn error_outside_of(&mut self, bound: Option<TyId>, t: Option<TyId>) -> Option<TyId> {
        let allowed = bound.map(|b| self.error_members(b)).unwrap_or_default();
        // `unknown` (or `any`) holds any thrown value, boxed (vir `widen_error`).
        let holds_all = |cx: &mut Self, b: TyId| {
            cx.ty.is_bottom(b)
                || matches!(
                    cx.dynamic(b),
                    Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
                )
        };
        if allowed.iter().any(|b| holds_all(self, *b)) {
            return None;
        }
        let allowed: FxHashSet<TyId> = allowed.into_iter().collect();
        let found = t.map(|t| self.error_members(t)).unwrap_or_default();
        found
            .into_iter()
            .find(|m| !self.ty.is_bottom(*m) && !self.error_fits(*m, &allowed))
    }

    /// Can an error of type `m` be stored as a member of `allowed` (an equal one, or a base
    /// class of `m`: the error value is upcast)?
    fn error_fits(&mut self, m: TyId, allowed: &FxHashSet<TyId>) -> bool {
        let mut cur = m;
        for _ in 0..65 {
            if allowed.contains(&cur) {
                return true;
            }
            match self.base_of(cur) {
                Some(p) => cur = p,
                None => return false,
            }
        }
        false
    }

    /// Does `t` mention a type parameter?
    pub(crate) fn mentions_params(&self, t: TyId) -> bool {
        let mut ps = vec![];
        crate::types::collect_params(&self.ty, t, &mut ps);
        !ps.is_empty() || matches!(self.ty.kind(t), TyKind::Param(_))
    }
}
