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
}
