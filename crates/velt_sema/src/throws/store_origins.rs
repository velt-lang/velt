//! Where a site's errors came from, for diagnostics only.
//!
//! A function type written without `throws` throws what is stored into it (`fn_types`), and a
//! type alias's body is one site for every value of the alias. A store into one value can then
//! make a call through another throw, and the error a `throws` clause refuses names neither
//! the type nor the store (#4975). Each store that adds error types to a site is recorded at
//! the span being checked, and the report of a call through a value of the site's type points
//! at both.
//!
//! The record goes with the seeds from one check to the next, as the sets do. It decides
//! nothing: seeds that differ only in it are equal, and a finished unit doesn't keep it.

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::fn_types::Portable;
use crate::ctx::Ctx;
use crate::hir::TyId;

/// Where the members of each site's set were stored from, and the sites of the calls through
/// function values.
#[derive(Clone, Debug, Default)]
pub(crate) struct StoreOrigins {
    /// By site, each member with the span of the first store that added it, and whether it
    /// reached the site only by its shape (`shape`).
    by_site: FxHashMap<Span, Vec<(Portable, Span, bool)>>,
    /// The store being checked: what is added to a site meanwhile was stored there.
    current: Option<Span>,
    /// What is added meanwhile goes to every site of the stored value's shape, the site it is
    /// stored into not being known (`Ctx::seed_fn_sites`).
    shape: bool,
    /// The sites a structural match finds meanwhile are the stored value's own written types
    /// (`Ctx::seed_source_sites`), not every site of its shape.
    own_sites: bool,
    /// By the span of a call through a function value, the value's type and the site it is
    /// read from, when known (this check's).
    calls: FxHashMap<Span, (TyId, Option<Span>)>,
}

/// Seeds that differ only in where their members came from are the same seeds.
impl PartialEq for StoreOrigins {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for StoreOrigins {}

/// A finished unit doesn't keep it: its sites' stores are explained in the check that made
/// them.
impl crate::units::codec::Codec for StoreOrigins {
    fn enc(&self, _: &mut crate::units::codec::Writer) {}

    fn dec(_: &mut crate::units::codec::Reader) -> Self {
        StoreOrigins::default()
    }
}

impl StoreOrigins {
    /// A check starts without the calls of the one before it.
    pub(super) fn for_new_check(&mut self) {
        self.calls.clear();
        self.current = None;
        self.shape = false;
        self.own_sites = false;
    }

    /// The members recorded, to name their definitions as this check does (`fn_types::rename`).
    pub(super) fn members_mut(&mut self) -> impl Iterator<Item = &mut Portable> {
        self.by_site.values_mut().flatten().map(|(p, ..)| p)
    }

    /// What is added from now on goes to the sites a structural match found (`on`), or not:
    /// the previous setting. Those are the sites of a shape unless they are the value's own.
    pub(super) fn by_shape(&mut self, on: bool) -> bool {
        let on = on && !self.own_sites;
        std::mem::replace(&mut self.shape, on)
    }

    /// Structural matches from now on find the stored value's own sites (`on`), or not: the
    /// previous setting.
    pub(super) fn own_sites(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.own_sites, on)
    }

    /// Where the member added last to site `s` was stored, as far as that is known.
    pub(super) fn last_store(&self, s: Span) -> Option<Span> {
        self.by_site.get(&s)?.last().map(|m| m.1)
    }

    /// `members` were added to site `s`: record them at the store being checked.
    pub(super) fn added(&mut self, s: Span, members: &[Portable]) {
        let Some(at) = self.current else {
            return;
        };
        let shape = self.shape;
        let have = self.by_site.entry(s).or_default();
        for m in members {
            if !have.iter().any(|(p, ..)| p == m) {
                have.push((m.clone(), at, shape));
            }
        }
    }
}

impl Ctx<'_> {
    /// `members` added to the sites a structural match found (`matching`), each recorded as
    /// reaching them by its shape.
    pub(super) fn add_by_shape(&mut self, matching: &[Span], members: &[Portable]) {
        let was = self.fn_sites.found.origins.by_shape(true);
        for &s in matching {
            self.add_to_site(s, members);
        }
        self.fn_sites.found.origins.by_shape(was);
    }

    /// Run `f`, recording what it adds to sites as stored at `at`.
    pub(crate) fn storing_at<T>(&mut self, at: Span, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = self.fn_sites.found.origins.current.replace(at);
        let out = f(self);
        self.fn_sites.found.origins.current = was;
        out
    }

    /// The call at `call` goes through a value of function type `fn_ty`, read from `site` when
    /// known.
    pub(crate) fn note_value_call(&mut self, call: Span, fn_ty: TyId, site: Option<Span>) {
        (self.fn_sites.found.origins.calls).insert(call, (fn_ty, site));
    }

    /// The sites the function value called at `at` may come from: the one it is read from, or
    /// those whose type is the value's, or else the generic ones it is an instance of (a
    /// generic alias's `type Thunk<T> = () => T`, whose site's type is written with `T`).
    pub(super) fn called_sites(&self, at: Span) -> Vec<Span> {
        let t = match self.fn_sites.found.origins.calls.get(&at) {
            Some(&(_, Some(s))) => return vec![s],
            Some(&(t, None)) => t,
            None => return vec![],
        };
        let equal: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| *g == t)
            .map(|(s, _)| *s)
            .collect();
        if !equal.is_empty() {
            return equal;
        }
        let generic: Vec<(Span, TyId)> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| self.mentions_params(*g))
            .copied()
            .collect();
        (generic.into_iter())
            .filter(|(_, g)| self.site_matches(*g, t, 0))
            .map(|(s, _)| s)
            .collect()
    }

    /// The store recorded as adding error `m` to site `s`.
    pub(super) fn recorded_store(&self, s: Span, m: TyId) -> Option<(Span, bool)> {
        let p = self.port_thrown(m)?;
        let stores = self.fn_sites.found.origins.by_site.get(&s)?;
        let (_, at, shape) = stores.iter().find(|(q, ..)| *q == p)?;
        Some((*at, *shape))
    }
}
