//! Function types written without `throws` that meet as members of one union, in a check
//! without error-set variables (`throws::vars`). With variables, two members that are one type
//! but for their variables are one member, and their variables one set (`Ctx::union_with`,
//! #5041): `F | K` of two aliases of `(x: i64) => i64` is one function type throwing what is
//! stored into either. Without variables each site's set is written into its type, so the two
//! members differ once a store into one of them throws something the other's set lacks. Here
//! the values of either site flow into the other ([`Ctx::site_flow`]), so the next check
//! resolves both with one set, and the union is the one member a check with variables makes
//! (#5181).

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use velt_common::Span;

impl Ctx<'_> {
    /// In a check without variables, are `t` and one of `members` equal but for the sets of the
    /// sites they hold in the same places? Then those sites' values flow into each other. Both
    /// stay members of this check's union: the sites are one set from the next check on, where
    /// the two are one type.
    pub(crate) fn join_site_twins(&mut self, t: TyId, members: &[TyId]) {
        if self.fn_sites.use_vars || self.fn_sites.is_last() || self.fn_sites.sites.is_empty() {
            return;
        }
        let mut t_sites = vec![];
        let plain_t = self.site_plain(t, &mut t_sites, 0);
        if t_sites.is_empty() {
            return;
        }
        for &m in members {
            let mut m_sites = vec![];
            if self.site_plain(m, &mut m_sites, 0) != plain_t || m_sites.len() != t_sites.len() {
                continue;
            }
            for (&a, &b) in t_sites.iter().zip(&m_sites) {
                if a == b {
                    continue;
                }
                let (from, to) = (self.spans_of_site(a), self.spans_of_site(b));
                for &x in &from {
                    for &y in &to {
                        self.site_flow(x, y);
                        self.site_flow(y, x);
                    }
                }
            }
        }
    }

    /// `t` with each part that is a site's type written without its errors (its `throws`, or
    /// the rejection type of the promise or generator it returns); the site types met, in order.
    fn site_plain(&mut self, t: TyId, sites: &mut Vec<TyId>, depth: u32) -> TyId {
        if depth > 32 {
            return t;
        }
        let k = self.ty.kind(t).clone();
        let is_site = matches!(k, TyKind::FnPtr { .. }) && !self.spans_of_site(t).is_empty();
        if is_site {
            sites.push(t);
        }
        let out = crate::types::map_children(&k, &mut |x| self.site_plain(x, sites, depth + 1));
        let out = match out {
            TyKind::FnPtr {
                params, ret, rest, ..
            } if is_site => {
                let never = self.ty.never;
                let ret = match self.rejection_error(ret) {
                    Some(_) => self.with_rejection_error(ret, never),
                    None => ret,
                };
                TyKind::FnPtr {
                    params,
                    ret,
                    throws: never,
                    rest,
                }
            }
            k => k,
        };
        self.ty.intern(out)
    }

    /// The spans of the sites resolved to type `t`.
    fn spans_of_site(&self, t: TyId) -> Vec<Span> {
        (self.fn_sites.sites.iter())
            .filter(|(_, g)| *g == t)
            .map(|(s, _)| *s)
            .collect()
    }
}
