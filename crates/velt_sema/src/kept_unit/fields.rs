//! Every field of the check's context, by what a check of the edited functions alone
//! (`crate::kept_unit`) does with it: the one list of what a pass may tell of a program that other
//! definitions read. The macro names every field of [`Ctx`], so a new one fails to build until it is
//! decided here: an answer a pass gains is either compared, or one of the kinds below.

use crate::ctx::Ctx;

macro_rules! fields {
    (
        sets: [$($set:ident),* $(,)?],
        flags: [$($flag:ident),* $(,)?],
        $($kind:ident: [$($p:ident),* $(,)?],)*
    ) => {
        /// The facts among `sets` and `flags` that are others in `cx` than in `done`, by name:
        /// the check of an edit that changes one is the whole program's.
        pub(super) fn changed(cx: &Ctx, done: &Ctx) -> Vec<&'static str> {
            let Ctx { $($set: _,)* $($flag: _,)* $($($p: _,)*)* } = cx;
            let mut out = vec![];
            $(
                if cx.$set.len() > done.$set.len() {
                    out.push(stringify!($set));
                }
            )*
            $(
                if cx.$flag != done.$flag {
                    out.push(stringify!($flag));
                }
            )*
            out
        }
    };
}

fields! {
    // Facts of the whole program that only grow while bodies are checked and passes run: another
    // size is another fact.
    sets: [
        shared_shapes, any_generic_entries, literal_this_ifaces, replaced_unions, hook_adapters,
        value_entries, never_seen, dyn_iface_targets, any_thread_callbacks, static_copies,
        callback_wrappers, any_fields,
    ],
    flags: [
        takes_never, any_unknown_views, primitive_guards, writes_undefined, var_union_matches,
        module_scripts, frozen_reads, any_off_fns, any_kept_fns, overload_sets,
        held_borrows_used, write_refusals, added_props,
    ],
    // Compared by `facts::grown`, under names a person reads.
    grown: [
        entries, entry_facts, impls, generic_fns, generic_called, readonly_twins, brands,
        nothing_slots, counted_objects, assigned_objects, disposed_explicitly, unset_fields,
        changes_held, reaches_writes, lock_free_callbacks, any_generator_casts, cpu_targets,
        fn_views, c_exports, c_thunks, native_callbacks, gen_throw, void_members_kept,
        kept_consts, method_facts, refusals_caught, added_hidden,
    ],
    // Compared, renumbered or put in place by `check`, `raised`, `replace` and `facts`, each in its
    // own way.
    special: [
        ty, defs, info, def_spans, unit_sums, unit_glue, erasure, objects, type_level,
        closure_changes, lazy, object_impls, iface_adapters, fn_sites, gpu, key_orders,
        generator_values, value_installs, diags, for_reload, body_records, cause_given,
        any_reasons, element_movers, units_walk,
    ],
    // Of one body or place each: the edited functions' go into the program (`facts::adopt`) or are
    // read by their own passes, and the others' stay.
    own: [
        fn_shapes, weak_crossed, defaults_checked, default_throws, generic_defaults,
        field_defaults_checked, closure_counts, dropped_closures, fn_defs, frozen_elems,
        loop_roots, literal_ifaces, literal_structs, dynamic_fn_closures, any_off_catches,
        catch_spans, promise_forwarders, nested_locals, decorator_uses, literal_orders,
        arrow_defaults, enclosing_class, static_this, static_copy_of, late_consts, group_defs,
        rec, delegate_closes, super_calls, rechecks, closure_defs, this_free_closures,
        slot_errors, widening_values, literal_types, catches_as_written, tag_tests,
        literal_found, any_uses, any_uses_found, late_returns, flat_bodies, key_bodies,
    ],
    // What a pass over the unit's functions reads or makes of the whole program: its answers are
    // other fields, or the definitions.
    passes: [
        synth_ifaces, union_views, runs_code, hooked_classes, glue_bodies, fn_values,
        any_calls_off_at, own_catches, any_endings, held_errors, throw_checks, kept_fns,
        object_copies, literal_unions, number_joins,
    ],
    // What the program declares, and how it is checked: an edit of a body changes none of it (one
    // that makes a type or declares a function is refused: `replace`, `located_since`).
    declared: [
        modules, root, gen, std_stubs, units, units_stage, unit_base, both_std_end,
        program_walk, copies_checked, members_asked, added_keys, wasm32, scopes, prelude,
        prelude_type_keys, aliases, extensions, std_known, make_std_known, kept_entries,
        entry_world, iface_writes, method_writes, part_ifaces, any, ext_impls, ext_by_iface,
        anon, array_twins, never_call_memo, brand_keys, generic_brands, unique_symbols,
        record_views, field_only, field_only_of, shapes_done, bodies_ok, sigq, shaped, laid_out,
        promoted_consts, asserted_rmw, read_bases, wider_bases, state_refused, global_props,
        thread_local_uses, unions, open_unions, recursive_unions, generic_recursive,
        recursive_union_insts, alias_names, generic_overrides, getter_only_setters,
        abstract_methods, defined_setters, defaults_open, adding, fills, field_inference,
        method_filled, provisional_slots, written_throws_fns, collected_defs, nested,
        decorated_checked, any_arguments, generic_arrow_fns, generic_arrow_all,
        unsafe_arrow_fns, c_async_fns, alias_blocked, kept_nested, closure_groups, group_names,
        has_overloads, in_keys, overloaded_methods, ide, for_fns, symbol_keys, protected_names,
        stack_base, stack_budget, held_borrows, settled_errors, ns_private, global_namespaces,
        type_defaults, std_missed, missing_hooks, js_api_modules, recovered, import_targets,
        unit_imports, loads, loads_added, recursive_union_instances,
    ],
    // Answers worked out from the rest, kept to be asked again.
    memo: [
        marked_aliases, ext_lookup, impl_index, ext_memo, ext_exists_memo, ext_memo_impls,
        key_order_seen, erase_twins, without_readonly, throwing_to_json, prelude_classes,
        canon_memo, canon_errors, error_member_memo, error_outside_memo, crossing_seen,
        value_of_classes, to_primitive_classes, canon_keys, canon_parts, primitive_statics,
        classes_below, groups, wrapped_params, written_literals, short_texts, ordered_classes,
        shared_memo, pure_fns, subclasses, adt_defs, symbol_members, list_view_holders,
        native_libraries, cause_written, decorator_scopes, export_memo,
    ],
    // State within one pass or one body's check, empty between them.
    empty: [
        bad_key_sites, closure_constraints, adapter_uses, in_blanket, impl_scope,
        readonly_widening, recursive, narrowed_fields, narrowed_methods, query_locals,
        checking_unused_aliases, shaping, ctor_this_calls, module_slots, global_cycles,
        fn_value_depth, cast_range, typing_globals, union_written, decl_spelling,
        display_params, method_getters, literal_hosts, literal_display, types_shown,
        iface_generators, unless_converts, converted_results, converted_params, copy_diags,
        copy_uses, once_diags, unwraps, jsx, reported_captures, reported_mutations, in_shared,
        texts_written, crossing_callbacks, matching_context, match_walk, checking, ret_checks,
        overridden, moved_consts, borrow_pass_errors, body_errors, throws_errors, fresh_checks,
        fn_hiding, kept_lists, param_field_writes, param_proxy_targets, deferred_ts_returns,
        poisoned, added_defs,
    ],
}
