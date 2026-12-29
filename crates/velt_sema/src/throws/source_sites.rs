//! The sites a stored value's function types come from, given the errors of the type it is
//! stored as (`fn_types`).
//!
//! A value whose functions throw less than the type it is stored as converts through a wrapper
//! when it is a function, or a fresh literal rebuilt element by element. A shared container
//! (a tuple or an array in a variable) can't be rebuilt: other code still reads it as its own
//! type. When that type's function types were written without `throws`, they are sites: they
//! take the errors of the type the value is stored as, and the next check finds both types
//! equal (#4941). `pair(good)` after `pair([() => { throw e; }, 1])`, with `good: [() =>
//! number, number]`: `good`'s type then throws what `pair`'s does, as TypeScript, which has no
//! error types, sees one type.
//!
//! So does the type a value is stored as take the `any` of calls through `any` (#6841): `const l:
//! Limited<(n: number) => number> = new Limited(f)`, where `Limited` may hold a wrapper of `f` as
//! `f`'s type (`throws::wrappers`). A named error type stays a mismatch, whose report says to write
//! the `throws`.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// A value of type `from` stored as a `to` whose functions, at the same places, throw (or
    /// reject with) more: add `to`'s errors at each place to the sites `from`'s function type
    /// there may come from (`seed_fn_sites`), and the `any` of `from`'s to those of `to`'s. True
    /// when a site took errors (the program is checked again).
    pub(crate) fn seed_source_sites(&mut self, from: TyId, to: TyId) -> bool {
        let mut seeded = false;
        // The sites `from`'s function types match are its own written types
        // (`throws::store_origins`).
        let was = self.fn_sites.found.origins.own_sites(true);
        self.source_sites_at(from, to, 0, &mut seeded);
        self.fn_sites.found.origins.own_sites(was);
        seeded
    }

    /// The places where `from` and `to` differ only in what a function there throws (or its
    /// promise rejects with): each place's function type in `from`, with what it throws in
    /// `from` and in `to` (`None`: nothing). For a "mismatched types" whose two types print
    /// alike, as a function type written without `throws` prints as written.
    pub(crate) fn error_set_differences(
        &mut self,
        from: TyId,
        to: TyId,
    ) -> Vec<(TyId, Option<TyId>, Option<TyId>)> {
        let mut out = vec![];
        self.differences_at(from, to, 0, &mut out);
        out
    }

    fn differences_at(
        &mut self,
        from: TyId,
        to: TyId,
        depth: u32,
        out: &mut Vec<(TyId, Option<TyId>, Option<TyId>)>,
    ) {
        let from = self.ty.core(from).unwrap_or(from);
        let to = self.ty.core(to).unwrap_or(to);
        if from == to || depth > 8 {
            return;
        }
        for (a, b) in self.parts(from, to) {
            self.differences_at(a, b, depth + 1, out);
        }
        if let Some((have, want)) = self.fn_errors_pair(from, to) {
            // A set that is `never`, or prints as `never`, throws nothing: with error-set
            // variables (`site_vars`) an empty set is a variable, not `never` itself (#5037).
            let never = self.ty.never;
            let some = |t: Option<TyId>| t.filter(|t| *t != never && self.display(*t) != "never");
            let (have, want) = (some(have), some(want));
            if have != want {
                out.push((from, have, want));
            }
        }
    }

    /// What function types `from` and `to` of the same parameters throw, with what their
    /// promises reject with.
    fn fn_errors_pair(&mut self, from: TyId, to: TyId) -> Option<(Option<TyId>, Option<TyId>)> {
        let (
            TyKind::FnPtr {
                params: pa,
                ret: ra,
                throws: a,
                rest: xa,
            },
            TyKind::FnPtr {
                params: pb,
                ret: rb,
                throws: b,
                rest: xb,
            },
        ) = (self.ty.kind(from).clone(), self.ty.kind(to).clone())
        else {
            return None;
        };
        if pa != pb || xa != xb {
            return None;
        }
        let (ea, eb) = (self.rejection_error(ra), self.rejection_error(rb));
        let have = self.join_errors(Some(a), ea);
        let want = self.join_errors(Some(b), eb);
        Some((have, want))
    }

    /// The component types of `from` and `to` at the same places: an array's elements, a
    /// tuple's, a generic type's arguments.
    fn parts(&self, from: TyId, to: TyId) -> Vec<(TyId, TyId)> {
        match (self.ty.kind(from).clone(), self.ty.kind(to).clone()) {
            (TyKind::Array(a), TyKind::Array(b)) => vec![(a, b)],
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) if xs.len() == ys.len() => {
                xs.into_iter().zip(ys).collect()
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if d == e && xs.len() == ys.len() => {
                xs.into_iter().zip(ys).collect()
            }
            _ => vec![],
        }
    }

    fn source_sites_at(&mut self, from: TyId, to: TyId, depth: u32, seeded: &mut bool) {
        let from = self.ty.core(from).unwrap_or(from);
        let to = self.ty.core(to).unwrap_or(to);
        if from == to || depth > 8 {
            return;
        }
        if let Some((have, want)) = self.fn_errors_pair(from, to) {
            // Only where `to` allows every error of `from` and more: one that allows less is a
            // mismatch the next check would report as well.
            let wider = self.error_outside(want, have).is_none()
                && self.error_outside(have, want).is_some();
            if let (true, Some(w)) = (wider, want) {
                *seeded |= self.seed_fn_sites(from, w, None, None);
            }
            // A function value itself has done so (`fn_throws_differ`).
            let outside = self.error_outside(want, have);
            if let Some(any) = outside.filter(|&t| depth > 0 && self.any_error() == Some(t)) {
                let was = self.fn_sites.found.origins.own_sites(false);
                *seeded |= self.seed_fn_sites(to, any, None, None);
                self.fn_sites.found.origins.own_sites(was);
            }
            return;
        }
        for (a, b) in self.parts(from, to) {
            self.source_sites_at(a, b, depth + 1, seeded);
        }
    }
}
