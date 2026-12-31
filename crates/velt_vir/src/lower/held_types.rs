//! The types the program's `any` values hold so far (`facts.dyn_types`), in an order that only the
//! program decides.
//!
//! Every conversion of an `any` to an interface goes through them all (any_iface.rs), and a large
//! program has a thousand such types and hundreds of such conversions, while a type's spelling may
//! be tens of kilobytes. So the spellings are kept ([`HeldTypes`]) and spelled once a pass.

use velt_sema::hir::TyId;

use super::{Cx, VtableKey};

/// The types held as `any` with their spellings, in the order of these.
#[derive(Default)]
pub(super) struct HeldTypes(Vec<(String, TyId)>);

impl Cx<'_> {
    /// Does some `any` value made so far hold a `t`?
    pub(super) fn held_as_any(&self, t: TyId) -> bool {
        // So far: which functions were built before this one.
        super::module_state::waves::wave_so_far(std::panic::Location::caller());
        super::record::own("what any values hold so far");
        self.facts.dyn_types.contains(&t)
    }

    /// The types `any` values hold so far, in an order that only the program decides.
    pub(super) fn types_held_as_any(&mut self) -> Vec<TyId> {
        super::module_state::waves::wave_so_far(std::panic::Location::caller());
        super::record::own("what any values hold so far");
        // In the order of the types' spelling, not of their ids: sema numbers types in the order
        // it meets them, which differs as std's modules load on demand or up front, and the order
        // of the comparisons (and of the layouts they lower first) is in the VIR. Types that spell
        // the same (object literals with the same fields and other methods) go in the order of
        // their descriptors, which lowering made as it met their values: asked each time, as one
        // may get its descriptor after the types were put in order.
        self.spell_held_types();
        let any_imp = self.hir.any_impl().unwrap_or(0);
        let mut held = Vec::with_capacity(self.held_types.0.len());
        for same in self.held_types.0.chunk_by(|a, b| a.0 == b.0) {
            let from = held.len();
            held.extend(same.iter().map(|(_, t)| *t));
            if same.len() > 1 {
                held[from..].sort_by_key(|t| {
                    let desc = self.lay.vtables.get(&VtableKey::Impl(any_imp, *t));
                    desc.map_or(u32::MAX, |s| s.0)
                });
            }
        }
        held
    }

    /// Bring [`HeldTypes`] up to the types held now. Types are added as functions are built, and those
    /// of a shared body are taken out for others (`Facts::take_types`): so their number alone doesn't
    /// tell whether they are the same.
    fn spell_held_types(&mut self) {
        let now = &self.facts.dyn_types;
        if self.held_types.0.len() == now.len()
            && self.held_types.0.iter().all(|(_, t)| now.contains(t))
        {
            return;
        }
        let was = std::mem::take(&mut self.held_types.0);
        let mut was: super::FxHashMap<TyId, String> =
            was.into_iter().map(|(k, t)| (t, k)).collect();
        let mut now: Vec<(String, TyId)> = (self.facts.dyn_types.iter())
            .map(|t| (was.remove(t).unwrap_or_else(|| self.spell_held(*t)), *t))
            .collect();
        now.sort_by(|a, b| a.0.cmp(&b.0));
        self.held_types = HeldTypes(now);
    }

    fn spell_held(&self, t: TyId) -> String {
        #[cfg(test)]
        super::impl_index::iface_work(0, 1);
        self.type_key(t)
    }
}
