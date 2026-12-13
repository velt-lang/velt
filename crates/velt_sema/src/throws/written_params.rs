//! The written parameter types of an interface method and of a method implementing it (a
//! class's, an object literal's generic one): the sites of each take what is stored into the
//! other's (#379).

use velt_common::Span;

use super::fn_types::is_call_site;
use crate::ctx::Ctx;

impl Ctx<'_> {
    /// The parameter declared at `iface` (an interface method's, its type written there) is
    /// implemented by the one declared at `own` (a class's method, or an object literal's
    /// generic method, each writing its own type): each site of the interface's type and the
    /// site written at the same place in the implementation's take what is stored into either
    /// (#379). Sites are paired in the order they are written; types written with other shapes
    /// are left unpaired.
    pub(crate) fn link_written_params(&mut self, iface: Span, own: Span) {
        let (Some(a), Some(b)) = (self.written_range(iface), self.written_range(own)) else {
            return;
        };
        let (from, to) = (self.sites_within(a), self.sites_within(b));
        if from.len() != to.len() {
            return;
        }
        // Both ways: a call through the interface passes the interface's type to the
        // implementation, so the two hold the same errors (one layout), and a call of the
        // implementation itself reaches the interface's callers' values too.
        for (f, t) in from.into_iter().zip(to) {
            self.site_flow(f, t);
            self.site_flow(t, f);
        }
    }

    /// The sites written within `range`, in the order written (a call site is its type's).
    fn sites_within(&self, range: Span) -> Vec<Span> {
        let Some(ids) = self.fn_sites.by_file.get(&range.file) else {
            return vec![];
        };
        let mut out: Vec<Span> = (ids.iter().map(|&i| self.fn_sites.sites[i].0))
            .filter(|s| !is_call_site(*s) && s.lo >= range.lo && s.hi <= range.hi)
            .collect();
        out.sort_by_key(|s| (s.lo, std::cmp::Reverse(s.hi)));
        out.dedup();
        out
    }
}
