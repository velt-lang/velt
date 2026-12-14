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
    /// By site, each member with the span of the first store that added it.
    by_site: FxHashMap<Span, Vec<(Portable, Span)>>,
    /// The store being checked: what is added to a site meanwhile was stored there.
    current: Option<Span>,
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
    }

    /// `members` were added to site `s`: record them at the store being checked.
    pub(super) fn added(&mut self, s: Span, members: &[Portable]) {
        let Some(at) = self.current else {
            return;
        };
        let have = self.by_site.entry(s).or_default();
        for m in members {
            if !have.iter().any(|(p, _)| p == m) {
                have.push((m.clone(), at));
            }
        }
    }
}

impl Ctx<'_> {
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
    /// those whose type is the value's.
    pub(super) fn called_sites(&self, at: Span) -> Vec<Span> {
        match self.fn_sites.found.origins.calls.get(&at) {
            Some(&(_, Some(s))) => vec![s],
            Some(&(t, None)) => (self.fn_sites.sites.iter())
                .filter(|(_, g)| *g == t)
                .map(|(s, _)| *s)
                .collect(),
            None => vec![],
        }
    }

    /// The store recorded as adding error `m` to site `s`.
    pub(super) fn recorded_store(&self, s: Span, m: TyId) -> Option<Span> {
        let p = self.port_thrown(m)?;
        let stores = self.fn_sites.found.origins.by_site.get(&s)?;
        stores.iter().find(|(q, _)| *q == p).map(|(_, at)| *at)
    }
}
