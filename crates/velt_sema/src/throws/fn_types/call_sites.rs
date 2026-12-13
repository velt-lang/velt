//! The call sites of function types returning a promise or a generator ([`super::call_site`]):
//! what a closure stored into one throws when called, before its promise or generator exists.

use velt_common::Span;

use super::{call_site, is_call_site};
use crate::ctx::Ctx;
use crate::hir::TyId;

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
}
