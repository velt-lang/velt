//! The facts' fields by name, for what a function told (record.rs).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{DefId, TyId};

use super::super::Cx;
use super::{CycleKey, Facts};

impl Facts {
    /// The place and the name of every field, for record.rs; one that is left out doesn't compile.
    pub(in crate::lower) fn fields(&self) -> Vec<(usize, &'static str)> {
        macro_rules! places {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = self;
                vec![$((std::ptr::from_ref($field).cast::<u8>() as usize, stringify!($field))),*]
            }};
        }
        places! {
            shares
            projections
            parts_out
            identity
            any_identity
            upcasts
            identity_borrows
            tuple_writes
            tuple_copies
            fn_tuple_writes
            fn_read_params
            transfers
            fn_compared
            fn_wrapper
            rest_wrapper
            rest_unwrap
            fn_compared_keys
            glue_compared
            generic_any_keys
            fn_edges
            fresh_made
            generic_any
            any_set
            any_try_set
            any_member_call
            any_has
            shared_fns
            cycle_walks
            any_delete
            array_owners
            any_keys
            any_reflect
            any_named_reads
            any_number
            contexts
            any_applies
            set_fns
            any_call_keys
            any_write_keys
            captures
            instances_asked
            vtable_types
            weak_seeds
            weak_ref_seeds
            weak_object
            dyn_types
            fn_held
            dyn_held
            fns_asked
            object_types
            object_from_dyn
            dyn_to_any
            proxy_new
            proxy_targets
            proxied
            proxied_any
            proxy_casts
            proxy_reads
            array_view_targets
            item_views
            record_view_targets
            record_shaped_targets
            tuple_view_targets
            tuple_view_sources
            unmet
            lock_values
            read_indirect
            made_in_read
            made_asked
            read_asks
            gens_ask
            closure_envs
            iface_impls
            alloc_sites
            gen_frames
            frozen_arrays
            never_fns
        }
    }
}

/// What a value of each function type may own: by the key it is made at, the parts of its closures' environments
/// ([`Cx::env_owned`]), and whether one is looked into whatever it owns (`Cx::env_refers`), as a part of no type.
type EnvParts = FxHashMap<Option<CycleKey>, FxHashSet<(TyId, bool)>>;

impl Cx<'_> {
    /// Forgets what was told of functions a reload's program no longer has.
    pub(in crate::lower) fn forget_gone(&mut self) {
        let hir = self.hir;
        let here = |d: DefId| !matches!(hir.def(d), velt_sema::hir::Def::Absent);
        let facts = &mut self.facts;
        facts.closure_envs.retain(|(_, d, _)| here(*d));
        facts.fresh_made.retain(|(d, ..)| here(*d));
        facts.gens_ask.retain(|d| here(*d));
        facts.gen_frames.retain(|(_, d, _)| here(*d));
    }

    /// Would no other function be lowered otherwise for what was told since `before`? A closure more is no news
    /// where values of its function type may own all it owns already: what is asked of them is which parts they
    /// may own (glue/drop_code.rs), and the counted types, which are compared apart, list the closures looked into.
    pub(in crate::lower) fn told_as_before(&mut self, mut before: Facts) -> bool {
        let now = std::mem::take(&mut self.facts.closure_envs);
        let was = std::mem::take(&mut before.closure_envs);
        let same = self.facts == before;
        self.facts.closure_envs = now;
        same && (self.facts.closure_envs == was || {
            let was = self.env_parts(was.iter().cloned().collect());
            self.env_parts(self.facts.closure_envs.iter().cloned().collect()) == was
        })
    }

    fn env_parts(&mut self, envs: Vec<(Option<CycleKey>, DefId, Vec<TyId>)>) -> EnvParts {
        let mut out = EnvParts::default();
        for (key, d, targs) in envs {
            let mut parts = self.env_owned(d, &targs);
            if self.hir.closure_changes().get(&d).is_some() {
                parts.push((TyId(u32::MAX), true));
            }
            out.entry(key).or_default().extend(parts);
        }
        out
    }
}
