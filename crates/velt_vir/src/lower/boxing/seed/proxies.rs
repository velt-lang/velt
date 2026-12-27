//! What a seed says of the types that may hold a proxy.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::super::set_kinds::HoldsDefs;
use super::names::Names;
use super::{CountedSeed, ProxySeed, ARRAY_VIEWS, TUPLE_VIEWS};
use crate::lower::can_throw::{Standing, Viewed};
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
        let names = match seed.for_build {
            true => self.numbered_names(),
            false => Names::default(),
        };
        let arrays = self.seeded_views(seed, &names);
        let Some((p, _)) = self.seeded_proxies(seed) else {
            return Standing {
                arrays,
                ..Standing::default()
            };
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
            arrays,
        }
    }

    /// The arrays `seed` says may be views, which `Cx::with_seed` takes with or without a proxy: those
    /// of a number, `bool` or `string` by their names, and any other name as some other array.
    fn seeded_views(&self, seed: &CountedSeed, names: &Names) -> Viewed {
        let mut viewed = Viewed::default();
        if seed.types.get(TUPLE_VIEWS).is_some_and(|s| !s.is_empty()) {
            viewed.note_tuple();
        }
        let Some(said) = seed.types.get(ARRAY_VIEWS).filter(|s| !s.is_empty()) else {
            return viewed;
        };
        let mut left = said.len();
        for t in (0..self.types.len() as u32).map(TyId) {
            let TyKind::Array(e) = self.raw_kind(t) else {
                continue;
            };
            let scalar = matches!(
                self.raw_kind(*e),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
            );
            if scalar && said.contains(&self.seed_type_name(t, names)) {
                viewed.note(&self.types, t);
                left = left.saturating_sub(1);
            }
        }
        if left > 0 {
            viewed.note_other();
        }
        viewed
    }
}
