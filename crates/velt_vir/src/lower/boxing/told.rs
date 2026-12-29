//! The facts' fields by name, for what a function told (record.rs).

use super::Facts;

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
            bared_fns
        }
    }
}
