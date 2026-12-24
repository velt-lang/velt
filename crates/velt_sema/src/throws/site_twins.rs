//! Function types written without `throws` that meet as members of one written union, in a
//! check without error-set variables (`throws::vars`). With variables, two members that are one
//! type but for their variables are one member, and their variables one set (`Ctx::union_with`,
//! #5041): `F | K` of two aliases of `(x: i64) => i64` is one function type throwing what is
//! stored into either. Without variables each site's set is written into its type, so the two
//! members differ once a store into one of them throws something the other's set lacks. Here
//! the values of either site flow into the other ([`Ctx::site_flow`]), so the next check
//! resolves both with one set, and the union is the one member a check with variables makes
//! (#5181). The sites are the ones each member is written with (an alias's body is resolved at
//! each use, its sites with it): another site whose set is the same, so whose type is too, is
//! not one of them.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;
use crate::type_walk::Walked;
use velt_common::Span;
use velt_syntax::ast;

/// How many sites of one member are looked at, at most: aliases that each name the one before
/// twice have twice its sites (#5969).
const MOST_SITES: usize = 256;

impl Ctx<'_> {
    /// Are the sites a written union's members resolve through looked at, in this check
    /// ([`Ctx::join_site_twins`])?
    pub(crate) fn tracks_site_twins(&self) -> bool {
        !self.fn_sites.use_vars && !self.fn_sites.is_last()
    }

    /// Resolve `p`, a written union's member; when `sites` is kept, add to it the sites `p`
    /// resolved through, in the order they were resolved.
    pub(crate) fn resolve_member_sites(
        &mut self,
        p: &ast::TypeExpr,
        env: &TyEnv,
        sites: &mut Option<Vec<Vec<Span>>>,
    ) -> TyId {
        let Some(sites) = sites else {
            return self.resolve_type(p, env);
        };
        let (t, own) = self.resolving_sites(|cx| cx.resolve_type(p, env));
        sites.push(own);
        t
    }

    /// What `resolve` gives, and the sites it resolved through, in order, in a check that looks
    /// at them. What is being resolved around it resolved through them too: a union nested in
    /// another's member, an alias resolved once for all its uses (`Ctx::alias_once`).
    pub(crate) fn resolving_sites(
        &mut self,
        resolve: impl FnOnce(&mut Self) -> TyId,
    ) -> (TyId, Vec<Span>) {
        if !self.tracks_site_twins() {
            return (resolve(self), vec![]);
        }
        let outer = self.fn_sites.resolving.replace(vec![]);
        let t = resolve(self);
        let own = std::mem::replace(&mut self.fn_sites.resolving, outer).unwrap_or_default();
        self.fn_sites.add_resolved(&own);
        (t, own)
    }

    /// In a check without variables, the members of a written union (`members`, each with the
    /// sites it resolved through, `sites`) that are equal but for the sets of the sites they
    /// hold in the same places: those sites' values flow into each other. Both stay members of
    /// this check's union; from the next check on the sites are one set, and the two one type.
    pub(crate) fn join_site_twins(&mut self, members: &[TyId], sites: Option<Vec<Vec<Span>>>) {
        let Some(sites) = sites else {
            return;
        };
        let mut walked = Walked::default();
        let plain: Vec<TyId> = (members.iter())
            .map(|&t| self.site_plain(t, &mut walked))
            .collect();
        for i in 0..members.len() {
            for j in i + 1..members.len() {
                let (a, b) = (&sites[i], &sites[j]);
                if a.is_empty() || a.len() != b.len() || plain[i] != plain[j] {
                    continue;
                }
                for (&x, &y) in a.iter().zip(b) {
                    self.site_flow(x, y);
                    self.site_flow(y, x);
                }
            }
        }
    }

    /// `t` with each part that is a site's type written without its errors (its `throws`, or
    /// the rejection type of the promise or generator it returns).
    fn site_plain(&mut self, t: TyId, walked: &mut Walked<TyId>) -> TyId {
        if let Some(r) = walked.known(t) {
            return r;
        }
        let k = self.ty.kind(t).clone();
        let is_site =
            matches!(k, TyKind::FnPtr { .. }) && (self.fn_sites.sites.iter()).any(|&(_, g)| g == t);
        let out = crate::types::map_children(&k, &mut |x| self.site_plain(x, walked));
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
        let r = self.ty.intern(out);
        walked.done(t, r);
        r
    }
}

impl super::fn_types::FnSites {
    /// Site `s` was resolved: one of those of the written union's member being resolved, if any.
    pub(super) fn note_resolved(&mut self, s: Span) {
        self.add_resolved(&[s]);
    }

    /// `sites` were resolved, as [`Self::note_resolved`] notes one.
    pub(crate) fn add_resolved(&mut self, sites: &[Span]) {
        if let Some(r) = &mut self.resolving {
            let room = MOST_SITES.saturating_sub(r.len());
            r.extend(sites.iter().take(room));
        }
    }
}
