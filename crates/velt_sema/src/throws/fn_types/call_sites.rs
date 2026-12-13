//! The call sites of function types returning a promise or a generator ([`super::call_site`]):
//! what a closure stored into one throws when called, before its promise or generator exists.

use velt_common::Span;

use super::{call_site, is_call_site};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// Is `t` the type of a function type written without `throws` in this check (a site)?
    pub(crate) fn is_fn_site_type(&self, t: TyId) -> bool {
        self.fn_sites.sites.iter().any(|&(_, g)| g == t)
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

    /// A value held as `any` called as function type `exp` (`dynamic_as_fn`), whose result is a
    /// `Promise<T>` written without an error type: the promise its call returns may reject
    /// with anything, so that site takes `any`'s error, as a call through `any` throws it
    /// (#4871). Seeded at each check, as the wrapper is made in each.
    pub(crate) fn seed_dynamic_rejection(&mut self, exp: TyId) {
        let Some(any) = self.any_type() else {
            return;
        };
        let TyKind::FnPtr { ret, .. } = *self.ty.kind(exp) else {
            return;
        };
        let Some(e) = self.ty.promise_error(ret) else {
            return;
        };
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
