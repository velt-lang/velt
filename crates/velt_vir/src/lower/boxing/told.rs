//! The facts' fields by name, for what a function told (record.rs) and for what an edit told (kept.rs).

use super::Facts;

/// Gives `$then` the name of every field; one that is left out doesn't compile.
macro_rules! every_field {
    ($then:ident) => {
        $then! {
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
            dyn_held
            fns_asked
            object_types
            object_from_dyn
            dyn_to_any
            proxy_new
            proxy_targets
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
    };
}

/// What `close_boxing` alone reads, whose result a reload compares, and `fresh_fn_diagnostics` and
/// `unfreeze_module_reach`, which it runs again (kept.rs).
const CLOSED: &[&str] = &[
    "shares",
    "projections",
    "parts_out",
    "upcasts",
    "transfers",
    "captures",
    "vtable_types",
    "closure_envs",
    "iface_impls",
    "fn_compared_keys",
    "generic_any_keys",
    "fn_edges",
    "fresh_made",
];

impl Facts {
    /// The place and the name of every field, for record.rs.
    pub(in crate::lower) fn fields(&self) -> Vec<(usize, &'static str)> {
        macro_rules! places {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = self;
                vec![$((std::ptr::from_ref($field).cast::<u8>() as usize, stringify!($field))),*]
            }};
        }
        every_field!(places)
    }

    /// The fields that say something else than in `was`, but for those only the closing step
    /// reads ([`CLOSED`]): what a function lowered with `was` may have been told otherwise.
    pub(in crate::lower) fn told_otherwise(&self, was: &Facts) -> Vec<&'static str> {
        macro_rules! differing {
            ($($field:ident)*) => {
                [$((self.$field != was.$field).then_some(stringify!($field))),*]
            };
        }
        let differing = every_field!(differing).into_iter().flatten();
        differing.filter(|f| !CLOSED.contains(f)).collect()
    }
}
