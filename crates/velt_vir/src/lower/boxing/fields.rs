//! The counted types' fields by name, for what a function asked (record.rs).

use super::{Boxing, CycleKey};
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
    reflect_names
    reflect_values
    reflect_hooks
    any_named_reads
    any_number
    contexts
    any_applies
    any_calls
    any_indexes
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
    weak_cells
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
    unwritten
    written_after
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

impl Boxing {
    /// Is it `before` but for the closures that trace glue looks into?
    pub(in crate::lower) fn looks_into_others(&self, before: &Boxing) -> bool {
        self.env_traced != before.env_traced && {
            let mut as_before = self.clone();
            as_before.env_traced.clone_from(&before.env_traced);
            as_before == *before
        }
    }

    /// The closures that trace glue looks into are those of `next`: the function types of which they are others.
    pub(in crate::lower) fn look_into(&mut self, next: &Boxing) -> Vec<CycleKey> {
        let o = crate::lower::record::between();
        let (was, is) = (self.env_traced.whole(o), next.env_traced.whole(o));
        let keys = is.keys().chain(was.keys().filter(|k| !is.contains_key(k)));
        let others = keys.filter(|k| was.get(k) != is.get(k)).cloned().collect();
        self.env_traced.clone_from(&next.env_traced);
        others
    }
}
