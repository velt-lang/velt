//! What a seed says of the types that may hold a proxy.

use velt_sema::hir::DefId;

use super::super::set_kinds::HoldsDefs;
use super::names::Names;
use super::{CountedSeed, ProxySeed};
use crate::lower::can_throw::Standing;
use crate::lower::record;
use crate::lower::Cx;

impl Cx<'_> {
    /// `seed`'s types that may hold a proxy, with the class of proxies: where this program has it
    /// and calls for the hooks of std that version did.
    pub(super) fn seeded_proxies<'s>(
        &self,
        seed: &'s CountedSeed,
    ) -> Option<(&'s ProxySeed, DefId)> {
        let hooks = self.hir.hooks_demanded().set();
        let class = self.find_proxy_class()?;
        let proxies = seed.proxies.as_ref().filter(|p| p.hooks.within(hooks));
        proxies.map(|p| (p, class))
    }

    /// What `seed` says a proxy may stand in for, before any type is asked for: what throws depends
    /// on it, and the types on what throws (can_throw/standing.rs).
    pub(in crate::lower) fn seeded_standing(&self, seed: &CountedSeed) -> Standing {
        let Some((p, _)) = self.seeded_proxies(seed) else {
            return Standing::default();
        };
        let names = match seed.for_build {
            true => self.numbered_names(),
            false => Names::default(),
        };
        let roots = (0..self.hir.all_defs(record::between()).len() as u32)
            .map(DefId)
            .filter(|&d| self.def_belongs(d, HoldsDefs::Roots))
            .filter(|&d| {
                self.seed_def_name(d, &names)
                    .is_some_and(|n| p.roots.contains(&n))
            })
            .collect();
        Standing {
            roots,
            shapes: p.shapes.clone(),
        }
    }
}
