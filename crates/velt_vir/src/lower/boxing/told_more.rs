//! What a reload of `velt dev` compares of the facts ([`Facts`]) once it has lowered the edited functions
//! again (kept.rs). A function that comes to the program tells facts of its own: most are read by
//! nothing but `close_boxing`, whose outcome, the counted types, is compared as a whole right after.

use super::Facts;

impl Facts {
    /// The first fact that code already lowered may have been built with, and that is another than in
    /// `was`, the facts before.
    pub(in crate::lower) fn told_more(&self, was: &Facts) -> Option<&'static str> {
        // Every field by name: a new one doesn't compile until it is put where it belongs.
        let Facts {
            // Read while functions are built (glue, the tables of dynamic values, views, proxies).
            closure_envs,
            dyn_types,
            dyn_held,
            iface_impls,
            proxy_new,
            proxy_targets,
            proxied,
            proxied_any,
            proxy_casts,
            proxy_reads,
            array_view_targets,
            item_views,
            record_view_targets,
            record_shaped_targets,
            tuple_view_targets,
            tuple_view_sources,
            glue_compared,
            unmet,
            alloc_sites,
            any_identity,
            // What a function writes in place is asked about the functions before it that only read a
            // parameter, whose own fact `close_tuples` has used up by then.
            tuple_writes,
            fn_tuple_writes,
            // Read by the diagnostics alone, which a reload asks for again.
            fn_edges: _,
            fresh_made: _,
            fn_compared_keys: _,
            generic_any_keys: _,
            // Read by `close_boxing` alone.
            shares: _,
            projections: _,
            parts_out: _,
            identity: _,
            upcasts: _,
            identity_borrows: _,
            tuple_copies: _,
            fn_read_params: _,
            transfers: _,
            fn_compared: _,
            fn_wrapper: _,
            rest_wrapper: _,
            rest_unwrap: _,
            generic_any: _,
            any_set: _,
            any_try_set: _,
            any_member_call: _,
            any_has: _,
            shared_fns: _,
            cycle_walks: _,
            any_delete: _,
            array_owners: _,
            any_keys: _,
            any_reflect: _,
            any_named_reads: _,
            any_number: _,
            contexts: _,
            any_applies: _,
            set_fns: _,
            any_call_keys: _,
            any_write_keys: _,
            captures: _,
            instances_asked: _,
            vtable_types: _,
            weak_seeds: _,
            weak_ref_seeds: _,
            weak_object: _,
            fn_held: _,
            fns_asked: _,
            object_types: _,
            object_from_dyn: _,
            dyn_to_any: _,
            lock_values: _,
            read_indirect: _,
            made_in_read: _,
            made_asked: _,
            read_asks: _,
            gens_ask: _,
            gen_frames: _,
            frozen_arrays: _,
            never_fns: _,
        } = self;
        macro_rules! compared {
            ($($fact:ident)*) => {
                $(if *$fact != was.$fact {
                    return Some(stringify!($fact));
                })*
            };
        }
        compared!(
            closure_envs dyn_types dyn_held iface_impls proxy_new
            proxy_targets proxied proxied_any proxy_casts proxy_reads
            array_view_targets item_views record_view_targets record_shaped_targets tuple_view_targets
            tuple_view_sources glue_compared unmet alloc_sites any_identity
            tuple_writes fn_tuple_writes
        );
        None
    }
}
