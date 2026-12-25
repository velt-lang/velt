//! What is stored into function types written without `throws`: the errors a site gets, and those a
//! call through such a type throws (`fn_types`).

use velt_common::Span;

use super::Portable;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// A closure throwing `err` is used as a value of function type `used_as`, which does not
    /// allow it: add `err` to the sites `used_as` may come from. False when no site matches or
    /// `err` can't be kept (then the use is reported). Any thrown type another check can hold is
    /// kept (`null`, a string, a class), as JavaScript may throw any value.
    pub(crate) fn seed_fn_sites(
        &mut self,
        used_as: TyId,
        err: TyId,
        site: Option<Span>,
        value: Option<TyId>,
    ) -> bool {
        let mut members = vec![];
        for m in self.error_members(err) {
            match self.port_thrown(m) {
                Some(p) => members.push(p),
                None => return false,
            }
        }
        // Where the value is stored is not known, but `used_as`'s error type is the variable of
        // the site it was written at: that site. So an instance of a generic alias, whose site
        // is written in terms of its parameters (`(...args: TArgs) => R` at `[T1]`, which the
        // structural match below can't relate, #3033), takes the value's errors, and no other
        // site does: a value converted into a site (an adapter, a callable's `#call`) flows
        // there.
        let site = site.or_else(|| self.var_site(used_as));
        // Stored into a known site: that one, and the sites its values flow to.
        if let Some(s) = site {
            self.fn_sites.var_values.extend(value);
            self.add_to_site(s, &members);
            return true;
        }
        let matching: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| self.site_matches(*g, used_as, 0))
            .map(|(s, _)| *s)
            .collect();
        // A value of type `value` (a conversion's source) may also be converted into a site
        // its variable names in this check: then that is where it goes, and a same-shaped site
        // no such value reaches doesn't take its errors (#3054). Decided at the end of the
        // check.
        if let Some(v) = value {
            let found = !matching.is_empty();
            self.fn_sites.structural.push((v, matching, members));
            return found;
        }
        self.add_by_shape(&matching, &members);
        !matching.is_empty()
    }

    /// What a call through a value of function type `t` throws beyond what `t` says: what is
    /// stored into the sites `t` may come from, as found so far (`None` before anything is).
    /// The error types of the functions calling through such a type grow with them, and so
    /// do the sets of the sites those functions are stored into: the sets are propagated in
    /// the inference of one check (`throws::infer_all`), and the program is checked again
    /// once, with them.
    pub(crate) fn indirect_error(&mut self, t: TyId, site: Option<Span>) -> Option<TyId> {
        if self.fn_sites.found.sites.is_empty() {
            return None;
        }
        // A function returning a promise rejects with what is stored into its sites (its type
        // has those errors from the next check on); a call does not throw them.
        if let TyKind::FnPtr { ret, .. } = self.ty.kind(t) {
            if self.rejection_error(*ret).is_some() {
                return None;
            }
        }
        if let Some(s) = site {
            return self.site_set(s);
        }
        if let Some(e) = self.fn_sites.indirect.get(&t) {
            return *e;
        }
        let matching: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| self.site_matches(*g, t, 0))
            .map(|(s, _)| *s)
            .collect();
        let mut members = vec![];
        for s in matching {
            for p in self
                .fn_sites
                .found
                .sites
                .get(&s)
                .cloned()
                .unwrap_or_default()
            {
                members.extend(self.unport(&p));
            }
        }
        let e = self.error_union(&members);
        self.fn_sites.indirect.insert(t, e);
        e
    }

    /// Did this check start with error `m` in the sets of `sites` (some)?
    pub(in crate::throws) fn sites_had(&self, sites: &[Span], m: TyId) -> bool {
        let Some(m) = self.port_thrown(m) else {
            return false;
        };
        let had = |s| {
            let set = self.fn_sites.seeds.sites.get(s);
            set.is_some_and(|v| v.contains(&m))
        };
        !sites.is_empty() && sites.iter().all(had)
    }

    /// Add `members` to the seeds of site `s`.
    pub(in crate::throws) fn add_seed(&mut self, s: Span, members: Vec<Portable>) {
        self.add_to_site(s, &members);
    }
}
