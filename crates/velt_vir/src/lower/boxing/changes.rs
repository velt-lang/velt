//! What a pass of the lowering changed in the counted types (`VELT_LOWER_PROFILE`).

use super::Boxing;

impl Boxing {
    /// The fields that differ from `next`, each with its value there and here: its number of
    /// entries for a set, or the flag (`VELT_LOWER_PROFILE`).
    pub(in crate::lower) fn changes(&self, next: &Boxing) -> String {
        let mut out = vec![];
        macro_rules! field {
            ($($f:ident),*) => {$(
                if self.$f != next.$f {
                    let size = |d: String| match d.as_str() {
                        "{}" | "[]" | "None" => "0".to_string(),
                        _ if d.starts_with(['{', '[']) => (d.matches(", ").count() + 1).to_string(),
                        _ => d,
                    };
                    out.push(format!("{} {}->{}", stringify!($f), size(format!("{:?}", self.$f)), size(format!("{:?}", next.$f))));
                }
            )*};
        }
        field!(
            roots,
            boxes,
            interior,
            identity_dyns,
            any_identity,
            fn_identity,
            fn_wrappers,
            callable_anys,
            rest_wrappers,
            generic_any,
            any_writes,
            any_try_writes,
            any_members,
            fn_props,
            fn_views,
            any_has,
            any_delete,
            array_owners,
            any_keys,
            any_reflect,
            reflect_names,
            reflect_values,
            reflect_hooks,
            any_named_reads,
            any_number,
            contexts,
            any_applies,
            any_calls,
            any_indexes,
            set_fns,
            any_promise_types,
            any_never_calls,
            any_call_keys,
            any_write_keys,
            recursive,
            transferred,
            weak_graph_roots,
            weak_roots,
            weak,
            weak_graph,
            cycles,
            weak_object,
            dyn_types,
            any_held,
            direct_fns,
            dyn_to_any,
            class_instances,
            proxy_roots,
            proxy_types,
            proxies_anywhere,
            proxy_class,
            proxy_traced,
            array_views,
            record_views,
            record_shaped,
            tuple_views,
            frozen_arrays,
            unwritten,
            written_after,
            never_fns,
            bared_fns,
            lock_values,
            lock_roots,
            lock_boxes,
            lock_exclusive,
            lock_builds,
            gens_ask,
            read_indirect,
            shared_fns,
            cycle_walks,
            built_classes,
            gen_types,
            iface_traced,
            env_traced,
            weak_envs,
            weak_cells,
            closures_traced
        );
        out.join(", ")
    }
}
