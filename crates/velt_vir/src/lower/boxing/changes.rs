//! What a pass of the lowering changed in the counted types (`VELT_LOWER_PROFILE`).

use velt_sema::hir::TyId;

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

    /// In what `next` is this with more types in its sets, all of them `new`: of which no function lowered before
    /// could have asked anything. `None`: otherwise. Not where a set had none: that is asked of all. The closures
    /// that the trace glue looks into are not compared.
    pub(in crate::lower) fn grew_by_new(
        &self,
        next: &Boxing,
        is_new: impl Fn(TyId) -> bool,
    ) -> Option<Grew> {
        let o = crate::lower::record::between();
        let mut with = self.clone();
        with.env_traced.clone_from(&next.env_traced);
        let mut counted = false;
        macro_rules! more {
            ($($f:ident)*) => {$(
                for &x in next.$f.all(o) {
                    if !with.$f.peek(&x) {
                        if self.$f.all(o).next().is_none() || !is_new(x) {
                            return None;
                        }
                        with.$f.extend([x]);
                        counted = true;
                    }
                }
            )*};
        }
        // (None of these says how a value of the type is laid out, which was asked already.)
        more!(interior transferred dyn_types proxy_types);
        let targets = with.proxy_traced != next.proxy_traced;
        with.proxy_traced.clone_from(&next.proxy_traced);
        (with == *next).then_some(match (counted, targets) {
            (true, _) => Grew::Counted,
            (false, true) => Grew::ProxyTargets,
            (false, false) => Grew::Nothing,
        })
    }

    /// Is `next` from here on, but for the closures that the trace glue looks into.
    pub(in crate::lower) fn take_but_traced(&mut self, next: &Boxing) {
        let traced = std::mem::replace(self, next.clone()).env_traced;
        self.env_traced = traced;
    }

    /// May values of some object type be proxies?
    pub(in crate::lower) fn has_proxy_types(&self) -> bool {
        (self.proxy_types.all(crate::lower::record::between()).next()).is_some()
    }

    /// Counts the object type `t`, whose values may be given to another task, and with `proxies` be one.
    pub(in crate::lower) fn count(&mut self, t: TyId, proxies: bool) {
        self.boxes.insert(t);
        self.transferred.insert(t);
        if proxies {
            self.proxy_types.insert(t);
        }
    }
}

/// See [`Boxing::grew_by_new`].
pub(in crate::lower) enum Grew {
    Nothing,
    ProxyTargets,
    Counted,
}
