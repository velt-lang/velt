//! What a seed says of the types that may hold a proxy.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::super::set_kinds::HoldsDefs;
use super::names::Names;
use super::{Boxing, CountedSeed, ProxySeed, ARRAY_VIEWS, RECORD_VIEWS, TUPLE_VIEWS};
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
            true => self.numbered_names().clone(),
            false => Names::default(),
        };
        let arrays = self.seeded_views(seed, &names, ARRAY_VIEWS, |cx, t| match cx.raw_kind(t) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        });
        let records = self.seeded_views(seed, &names, RECORD_VIEWS, Self::view_record_value);
        let Some((p, _)) = self.seeded_proxies(seed) else {
            return Standing {
                arrays,
                records,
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
            records,
            // (`Cx::take_can_throw` has them.)
            ..Standing::default()
        }
    }

    /// The arrays, or the records, `seed` says may be views (`list` of its types), which `Cx::with_seed`
    /// takes with or without a proxy: a type this program has so far by its name, and what is left as
    /// some other one. `of`: the type of the elements, or of the values.
    fn seeded_views(
        &self,
        seed: &CountedSeed,
        names: &Names,
        list: usize,
        of: impl Fn(&Self, TyId) -> Option<TyId>,
    ) -> Viewed {
        let mut viewed = Viewed::default();
        if list == ARRAY_VIEWS && seed.types.get(TUPLE_VIEWS).is_some_and(|s| !s.is_empty()) {
            viewed.note_tuple();
        }
        let Some(said) = seed.types.get(list).filter(|s| !s.is_empty()) else {
            return viewed;
        };
        let mut left = said.len();
        for t in (0..self.types.len() as u32).map(TyId) {
            let Some(e) = of(self, t) else {
                continue;
            };
            if said.contains(&self.seed_type_name(t, names)) {
                viewed.note_of(&|d| self.hir.def(d), &self.types, e);
                left = left.saturating_sub(1);
            }
        }
        if left > 0 {
            viewed.note_other();
        }
        viewed
    }
}

impl Cx<'_> {
    /// Whether the lowering of this pass, started from a seed, has to be done again without it: a
    /// lock's `read` may follow the seed ([`Cx::excludes_by_facts`]), or the seed's
    /// program made proxies and this one makes none (boxing/seed.rs).
    pub(in crate::lower) fn seed_outlived(&mut self, next: &Boxing) -> bool {
        self.excludes_by_facts(next)
            || (next.proxies_anywhere.get() && !self.makes_proxies_anywhere())
    }
}
