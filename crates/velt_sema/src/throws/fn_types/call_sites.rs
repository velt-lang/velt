//! The call sites of function types returning a promise or a generator ([`super::call_site`]):
//! what a closure stored into one throws when called, before its promise or generator exists.

use velt_common::Span;

use super::{call_site, is_call_site};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The function type `t`, written with `throws` in `module`: in a program's module, a value
    /// held as `any` doesn't convert to it when its `throws` can't hold what that value throws
    /// (`report_dynamic_throws`).
    pub(super) fn note_written_throws(&mut self, t: TyId, module: usize) {
        if self.scopes.get(module).is_some_and(|s| !s.is_std) {
            self.written_throws_fns.insert(t);
        }
    }

    /// Is `t` the type of a function type written without `throws` in this check (a site)?
    pub(crate) fn is_fn_site_type(&self, t: TyId) -> bool {
        self.fn_sites.sites.iter().any(|&(_, g)| g == t)
    }

    /// Can the function type `t` take whatever a function stored into it throws: is it one of the
    /// program's written without `throws`, or an instance of one (its errors are inferred), and
    /// not also written with a `throws`?
    pub(crate) fn takes_any_error(&self, t: TyId) -> bool {
        !self.written_throws_fns.contains(&t)
            && (self.fn_sites.site_types.contains(&t)
                || (self.fn_sites.generic_sites.iter()).any(|&g| self.instance_with_errors(g, t)))
    }

    /// Is function type `t` an instance of site type `g`, with `g`'s errors? One that only looks
    /// like it, `(f: () => void) => void` beside `(x: T) => void`, has its own: errors stored into
    /// `g` never reach it.
    pub(in crate::throws) fn instance_with_errors(&self, g: TyId, t: TyId) -> bool {
        let (TyKind::FnPtr { throws: a, .. }, TyKind::FnPtr { throws: b, .. }) =
            (self.ty.kind(g), self.ty.kind(t))
        else {
            return self.site_matches(g, t, 0);
        };
        (a == b || self.has_type_params(*a)) && self.site_matches(g, t, 0)
    }

    /// Does the function type `t` (or `t | null`) a closure is checked against take the `any` of the closure's
    /// calls through `any` (`throws::any_calls`, #5451)? As [`Self::takes_any_error`], in the
    /// checks after the first, whose sets can still grow: in the last one a report of an `any`
    /// its set lacks would have nowhere to go.
    pub(crate) fn infers_any_error(&self, t: TyId) -> bool {
        self.sites_may_grow() && self.infers_its_errors(t)
    }

    /// Is the function type `t` (or `t | null`) one whose errors are inferred, also in the last
    /// check, where its set takes no more: there a closure that throws an error the set lacks is
    /// refused, with a note that the inference hit its limit (`throws::checks`).
    pub(crate) fn infers_its_errors(&self, t: TyId) -> bool {
        // (An optional member's type, `f?: F`, is an option.)
        let f = self.ty.core(t).unwrap_or(t);
        // `() => T` of a generic function whose `T` this closure's result decides, or an instance
        // of a `() => T | Promise<T>`.
        let generic = |cx: &Self| {
            let throws = |t: TyId| match cx.ty.kind(t) {
                TyKind::FnPtr { throws, .. } => Some(*throws),
                _ => None,
            };
            !cx.written_throws_fns.contains(&f)
                && (cx.fn_sites.generic_sites.iter())
                    .any(|&g| throws(g) == throws(f) && cx.site_matches_open(g, f))
        };
        self.takes_any_error(f) || generic(self)
    }

    /// May the sets of the program's sites still grow: is this not its last check?
    pub(crate) fn sites_may_grow(&self) -> bool {
        !self.fn_sites.is_last()
    }

    /// A function of type `h`, a site's, held as `any` may be stored as the function type `f`,
    /// another site's (`body/expr/dynamic_write_views.rs`), which takes whatever a call through
    /// `any` throws. `h`, the same type but for its errors, takes it as well: from the next check
    /// on the two are one type, so the function is stored as it is, with no closure around it.
    pub(crate) fn join_held_twin(&mut self, h: TyId) {
        let Some(any) = self.any_type().filter(|_| self.any_calls_flagged()) else {
            return;
        };
        self.seed_fn_sites(h, any, None, None);
    }

    /// Are the function types `a` and `b`, without type parameters, one type but for what they
    /// throw?
    pub(crate) fn same_but_errors(&self, a: TyId, b: TyId) -> bool {
        self.site_matches(a, b, 0) && self.site_matches(b, a, 0)
    }

    /// What a closure of type `used_as`, returning a promise or a generator, throws when called
    /// (`err`), stored where no site is known: the call sites of the sites `used_as` matches
    /// ([`call_site`]), as [`Self::seed_fn_sites`] stores into their own.
    pub(crate) fn seed_fn_call_sites(&mut self, used_as: TyId, err: TyId) -> bool {
        let mut members = vec![];
        for m in self.error_members(err) {
            match self.port_thrown(m) {
                Some(p) => members.push(p),
                None => return false,
            }
        }
        let matching: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(s, g)| !is_call_site(*s) && self.site_matches(*g, used_as, 0))
            .map(|(s, _)| call_site(*s))
            .collect();
        for &s in &matching {
            self.add_to_site(s, &members);
        }
        !matching.is_empty()
    }

    /// What a function of type `from` throws when called (`err`), stored into function type
    /// `to`, which returns a promise or a generator (`rejects`): it goes to `to`'s call site, as
    /// in a check with variables, where that is the call site's variable. Without variables
    /// (`VELT_NO_SITE_VARS`, or checked again with the sets written in), the call site of the
    /// site written for `to`, or with none known those of the sites `to` matches, so both checks
    /// keep it out of what the promise rejects with. True when a call site took it.
    pub(in crate::throws) fn seed_call_errors(
        &mut self,
        from: TyId,
        to: TyId,
        err: TyId,
        rejects: bool,
    ) -> bool {
        if err == self.ty.never {
            return false;
        }
        if let Some(k) = self.call_var_site(to) {
            self.seed_fn_sites(to, err, Some(k), Some(from));
            return true;
        }
        let TyKind::FnPtr { throws, .. } = *self.ty.kind(to) else {
            return false;
        };
        if !rejects || self.err_var(throws).is_some() {
            return false;
        }
        match self.own_target_site(to) {
            Some(s) => self.seed_fn_sites(to, err, Some(call_site(s)), Some(from)),
            None => self.seed_fn_call_sites(to, err),
        }
    }

    /// The current target site when it is the one written for `to` itself (not a promise's
    /// within its type, as `target_site` also finds).
    fn own_target_site(&self, to: TyId) -> Option<Span> {
        let s = self.fn_sites.target?;
        let to = self.site_core(to);
        let mut here = self.fn_sites.by_file.get(&s.file).into_iter().flatten();
        here.any(|&i| self.fn_sites.sites[i] == (s, to))
            .then_some(s)
    }

    /// A value held as `any` called as function type `exp` (`dynamic_as_fn`), whose result is a
    /// `Promise<T>` written without an error type: the promise its call returns may reject
    /// with anything, so that site takes `any`'s error, as a call through `any` throws it
    /// (#4871), and so does the site of an `AsyncGenerator<T>`, and of a `Generator<T>` in a
    /// program whose calls through `any` throw. Seeded at each check, as the wrapper is made in each.
    pub(crate) fn seed_dynamic_rejection(&mut self, exp: TyId) {
        let Some(any) = self.any_type() else {
            return;
        };
        let TyKind::FnPtr { ret, .. } = *self.ty.kind(exp) else {
            return;
        };
        let Some(e) = self.rejection_error(ret) else {
            return;
        };
        // A sync generator's errors leave its `next()` as a call's do. An async one's reject the
        // promise of its `next()`, which no throwing call through `any` tells of.
        let sync =
            matches!(self.ty.kind(ret), TyKind::Adt(d, _) if Some(*d) == self.generator_class());
        if sync && !self.any_calls_flagged() {
            return;
        }
        if self.error_outside(Some(e), Some(any)).is_none() {
            return;
        }
        let written: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|&&(s, g)| g == exp && !is_call_site(s))
            .map(|&(s, _)| s)
            .collect();
        for s in written {
            if let Some(p) = self.promise_site_in(s, ret) {
                self.seed_site_with(p, any);
            }
        }
    }
}
