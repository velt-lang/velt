//! The counted types' fields by name, for what a function asked (record.rs).

use super::Boxing;
use crate::lower::ask::Field;
use crate::lower::record::Said;

/// What is asked of it is a question of its own (`Cx::cycle_class`, `FnLower::cycle_roots`).
impl Field for super::cycles::ClosedCycles {
    fn ask(&self, _: &Said) -> Option<Said> {
        None
    }
}

macro_rules! fields {
    ($($field:ident)*) => {
        impl Boxing {
            /// The place and the name of every field, for record.rs; one that is left out doesn't
            /// compile.
            pub(in crate::lower) fn fields(&self) -> Vec<(usize, &'static str)> {
                let Boxing { $($field),* } = self;
                vec![$((std::ptr::from_ref($field) as usize, stringify!($field))),*]
            }

            /// The answer of the field `what` about `of`, asked again (keep/again.rs).
            pub(in crate::lower) fn ask_field(&self, what: &str, of: &Said) -> Option<Said> {
                match what {
                    $(stringify!($field) => self.$field.ask(of),)*
                    _ => None,
                }
            }
        }
    };
}

fields! {
    roots
    boxes
    interior
    identity_dyns
    any_identity
    fn_identity
    fn_wrappers
    callable_anys
    rest_wrappers
    generic_any
    any_writes
    any_try_writes
    any_members
    fn_props
    fn_views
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
    any_promise_types
    any_never_calls
    any_call_keys
    any_write_keys
    recursive
    transferred
    weak_roots
    weak_graph_roots
    weak
    cycles
    weak_object
    weak_graph
    dyn_types
    any_held
    direct_fns
    env_traced
    built_classes
    iface_traced
    gen_types
    weak_envs
    closures_traced
    dyn_to_any
    class_instances
    proxy_roots
    proxy_types
    proxies_anywhere
    proxy_class
    proxy_traced
    array_views
    record_views
    record_shaped
    tuple_views
    frozen_arrays
    never_fns
    bared_fns
    lock_values
    lock_roots
    lock_boxes
    lock_exclusive
    lock_builds
    gens_ask
    read_indirect
}
