//! What a check does after the source rewrites, in each round: every definition and body
//! checked, then the passes over the checked program (generated code, ownership, throws,
//! moves) and the whole program's checks ([`analyze`]).

use super::*;

/// Steps 1–5 and the checks of the whole program: the entry point, if there is one.
pub(crate) fn analyze(
    cx: &mut ctx::Ctx,
    root: usize,
    root_mod: &SourceModule,
    opts: CheckOptions,
) -> Option<hir::DefId> {
    check_definitions(cx);
    units::at::say_lists(cx);
    if crate::field_inference::starts_over(cx) || cx.load_refused() {
        return None;
    }
    if cx.objects.endless {
        return None;
    }
    // A check that keeps itself keeps this point too, once the generated code is checked: a
    // reload checks edited bodies again from here and runs the rest (`reanalyze`), the
    // generated code's check only when the edit demands other instances of it.
    if cx.body_records.is_some() {
        // Before the point that is kept: the edited bodies are checked with its answer.
        timings::pass("views: early", || crate::view_refusal::early::decide(cx));
        before_generated(cx);
        generated_phase(cx);
        // What the phase demanded last; nothing when it had no generated code to check.
        cx.for_reload.kept_demand = cx.gen.binding.last_found.clone();
        // A body edit starts from this copy. Give lowering's union templates their
        // definitions now so a new closure cannot take one of their numbers.
        cx.union_templates();
        kept::stash(cx);
        analyze_after_phase(cx);
    } else {
        analyze_after_bodies(cx);
    }
    // std's unit alone has no root of its own (`crate::units`). Its aliases nothing used are
    // checked here, with its unit: a check from it then checks only the app's.
    if cx.makes_unit() {
        if cx.units_stage == units::Stage::App {
            units::over::write_raised(cx);
        }
        alias_expand::check_unused_aliases(cx);
        return None;
    }
    // The app's passes ran with std's copy frozen, so a write to std is reported
    // (`velt-units:`); what follows builds the program, which writes every definition, as
    // after a check of both units (`units::check_definitions`).
    if cx.units_stage == units::Stage::App {
        cx.thaw_defs();
        // What the app's passes raised of std's definitions, written as a whole-program
        // check had written it during them (`units::raised`).
        units::raised::apply(cx);
    }
    // A check of both units in one context (`VELT_UNITS=1`) lifts the freeze before the passes
    // after the bodies, which write what they raise; the vtable slots the app's collection
    // added while std was frozen are kept beside std's classes until here, as by units.
    if cx.units && cx.units_stage == units::Stage::Both {
        units::raised::apply(cx);
    }
    let entry = main_fn::check_main(cx, root, root_mod, opts.require_main);
    // Shares lowering refuses, reported by a check too (#4882): the reachable code is known now.
    timings::pass("lock_copies::check", || lock_copies::check(cx, entry));
    alias_expand::check_unused_aliases(cx);
    entry
}

/// Should the program be checked again with held closures and `const me = this` sharing?
/// Borrowing in them only changes the cost, never which programs are accepted
/// (https://veltlang.com/docs/reference/functions/ "Captures"). So when some of them borrowed and a pass from
/// `demote_local_closures` on reported an error, the program is checked again with them
/// sharing, as it was before. Errors from the earlier passes (type errors) don't depend on
/// borrowing and never cause a second check. The CLI and the IDE both use this rule.
pub(crate) fn retry_sharing(cx: &ctx::Ctx) -> bool {
    cx.held_borrows_used && cx.borrow_pass_errors
}

pub(crate) fn error_count(cx: &ctx::Ctx) -> usize {
    cx.diags.iter().filter(|d| d.is_error()).count()
}

/// Steps 1–5: every definition and body checked ([`check_definitions`]), then ownership and
/// throws inferred and moves checked ([`analyze_after_bodies`]).
pub(crate) fn analyze_bodies(cx: &mut ctx::Ctx) {
    check_definitions(cx);
    if crate::field_inference::starts_over(cx) || cx.load_refused() || cx.objects.endless {
        return;
    }
    analyze_after_bodies(cx);
}

/// Every definition collected and every body checked.
fn check_definitions(cx: &mut ctx::Ctx) {
    if cx.units {
        units::check_definitions(cx);
        return;
    }
    timings::pass("script_tdz::check", || script_tdz::check(cx));
    timings::pass("collect::collect", || collect::collect(cx));
    cx.collected_defs = cx.defs.len();
    cx.move_hints(0);
    timings::pass("iface_defaults", || body::iface_defaults(cx, 0));
    timings::pass("decorators::check", || decorators::check(cx, 0));
    timings::pass("global_this::declare", || global_this::declare(cx));
    timings::pass("build_fill_bodies", || {
        body::expr::virtual_defaults::build_fill_bodies(cx, 0)
    });
    timings::pass("object_view_demand", || {
        object_view_demand::demand_proxy(cx)
    });
    timings::pass("field_inference", || crate::field_inference::infer(cx));
    if crate::field_inference::starts_over(cx) || cx.load_refused() {
        return;
    }
    timings::pass("body::check_bodies", || body::check_bodies(cx));
    crate::field_inference::converted_partials(cx);
}

/// What follows the bodies' check: generated code, ownership and throws inferred, moves checked.
fn analyze_after_bodies(cx: &mut ctx::Ctx) {
    timings::pass("static_tables::decide", || crate::static_tables::decide(cx));
    timings::pass("views: early", || crate::view_refusal::early::decide(cx));
    before_generated(cx);
    generated_phase(cx);
    body::expr::kept_lists::fill(cx);
    analyze_after_phase(cx);
}

/// What the checked bodies make of the program that generated code reads: the implementations a
/// wider bound implies, the entries of generic methods called through `any`, and the key orders.
/// Kept with the check: a reload asks whether an edit changes the last two
/// ([`before_generated_differs`]), and makes the first again (`analyze_after_phase`).
fn before_generated(cx: &mut ctx::Ctx) {
    cx.settled_errors.of_bodies = crate::rounds::errors_of(&cx.diags);
    crate::units::plant_late_error(cx);
    cx.make_implied();
    crate::any_defaults::method_calls::generic_entries(cx);
    // Before generated code reads the key orders.
    key_order_writes::note_dynamic_writes(cx);
    // Before what reads which types keep keys they lack.
    timings::pass("whole_copies::find", || {
        object_copies::whole_copies::find(cx, &[])
    });
    body::expr::kept_lists::fill(cx);
}

/// Would [`before_generated`] make something else of the bodies as they are now?
pub(crate) fn before_generated_differs(cx: &mut ctx::Ctx) -> bool {
    crate::any_defaults::method_calls::called(cx) != cx.for_reload.any_called_methods
        || key_order_writes::dynamic_orders(cx) != cx.for_reload.dynamic_orders
        || generated::model_orders_differ(cx)
        || body::expr::kept_lists::differ(cx)
        || object_copies::whole_copies::differ(cx)
}

/// The generated code collected, checked and bound ([`generated::phase`]).
fn generated_phase(cx: &mut ctx::Ctx) {
    // Code is generated for a program (`crate::units`): std's unit holds no generated module
    // (`generating::install` adds the ones the driver hands in to the app's copies), so it does not depend
    // on the check's generator; the app's stage generates for std's demands too.
    if cx.makes_unit() {
        return;
    }
    timings::pass("generated::phase", || generated::phase::run(cx));
}

/// The instances of generated functions the checked code reaches, without where.
pub(crate) fn demanded(cx: &mut ctx::Ctx) -> Vec<(hir::DefId, Vec<hir::TyId>)> {
    let found = generated::demand::compute(cx);
    found.into_iter().map(|(g, targs, _)| (g, targs)).collect()
}

/// [`analyze_after_bodies`] after the generated phase.
pub(crate) fn analyze_after_phase(cx: &mut ctx::Ctx) {
    crate::who_writes::after(cx, "the start");
    // Set once the object copies' check below has run (`Ctx::copies_checked`); a context copied
    // from std's unit may carry its stage's.
    cx.copies_checked = false;
    timings::pass("global_this::check_sites", || global_this::check_sites(cx));
    crate::who_writes::after(cx, "global_this::check_sites");
    // Before the passes that read conversions, and after every body is made.
    timings::pass("fits_made::strip_unmade", || {
        crate::fits_made::strip_unmade(cx)
    });
    crate::who_writes::after(cx, "fits_made::strip_unmade");
    timings::pass("module_scripts::declare", || module_scripts::declare(cx));
    crate::who_writes::after(cx, "module_scripts::declare");
    timings::pass("any_defaults::arrows", || {
        crate::any_defaults::arrows::default_fns(cx)
    });
    crate::who_writes::after(cx, "any_defaults::arrows");
    timings::pass("make_dynamic_impls", || {
        body::expr::dynamic_fn_views::make_dynamic_impls(cx)
    });
    crate::who_writes::after(cx, "make_dynamic_impls");
    cx.make_implied();
    // Every implementation exists now: those of interfaces whose methods are written get their
    // method setters (`iface_method_writes`).
    cx.finish_method_setters();
    // The setters of an interface written through one its values convert to are made too, before the
    // errors they throw are inferred (`throws::groups`).
    cx.upcast_writes();
    timings::pass("iface_method_values::check", || {
        crate::iface_method_values::check(cx)
    });
    crate::who_writes::after(cx, "iface_method_values::check");
    timings::pass("any_nested_unions::check", || {
        crate::body::expr::any_nested_unions::check(cx)
    });
    crate::who_writes::after(cx, "any_nested_unions::check");
    timings::pass("check_adapter_writes", || cx.check_adapter_writes());
    crate::who_writes::after(cx, "check_adapter_writes");
    timings::pass("check_adapted_array_reads", || {
        cx.check_adapted_array_reads()
    });
    crate::who_writes::after(cx, "check_adapted_array_reads");
    timings::pass("absent_fields::check", || absent_fields::check(cx));
    crate::who_writes::after(cx, "absent_fields::check");
    timings::pass("ctor_reads::check", || crate::ctor_reads::check(cx));
    crate::who_writes::after(cx, "ctor_reads::check");
    timings::pass("undefined_tests::strip_unless_needed", || {
        crate::undefined_tests::strip_unless_needed(cx)
    });
    crate::who_writes::after(cx, "undefined_tests::strip_unless_needed");
    timings::pass("fresh_returns::check", || fresh_returns::check(cx));
    crate::who_writes::after(cx, "fresh_returns::check");
    timings::pass("generic_override_sites::check", || {
        generic_override_sites::check(cx)
    });
    crate::who_writes::after(cx, "generic_override_sites::check");
    timings::pass("generic_fns::mark_shared_values", || {
        generic_fns::mark_shared_values(cx)
    });
    crate::who_writes::after(cx, "generic_fns::mark_shared_values");
    // Growing generic recursion, and generic types that refer to themselves at a growing type
    // argument, have infinitely many instantiations: the passes below would never finish.
    if timings::pass("instantiation_cycles::check", || {
        instantiation_cycles::check(cx) || expansive_types::check(cx)
    }) {
        return;
    }
    // After the cycles: it carries calls and conversions through instantiations.
    timings::pass("any_iface_sites::check", || any_iface_sites::check(cx));
    crate::who_writes::after(cx, "any_iface_sites::check");
    timings::pass("added_define_fns::check", || added_define_fns::check(cx));
    crate::who_writes::after(cx, "added_define_fns::check");
    // Before the passes that read instantiated types: deferred types reduced per instance.
    timings::pass("type_level::instances::reach", || {
        type_level::instances::reach(cx)
    });
    crate::who_writes::after(cx, "type_level::instances::reach");
    timings::pass("hooks::check_shapes", || hooks::check_shapes(cx));
    crate::who_writes::after(cx, "hooks::check_shapes");
    body::lazy_std::finish_live(cx);
    let before = error_count(cx);
    generated::bind::fix_modes(cx);
    units::app_reads_shared(cx);
    crate::gpu::share_params(cx);
    cx.body_errors = crate::rounds::plain_errors(&cx.diags);
    if cx.rules.over() {
        return;
    }
    // Its answer reads every function, so it is found before a pass has one out (`DefTable::lend`).
    if !cx.makes_unit() {
        names_cause::gives_cause(cx);
    }
    let sites = timings::pass("ownership_passes", || ownership_passes(cx));
    crate::who_writes::after(cx, "ownership_passes");
    if cx.fn_sites.again() || cx.rules.over() {
        return;
    }
    ownership::sync_hidden_entries(cx);
    cx.borrow_pass_errors = error_count(cx) > before + cx.throws_errors;
    kept_consts::keep_readers(cx);
    body::lazy_std::finish_kept(cx);
    // After `ownership_passes`: the JSON pass records the types `JSON.stringify` writes.
    // Conversions are all made: a check below widens no layout (`collect::extended_layouts`).
    cx.objects.layouts.sealed = true;
    layout_merge::check_looks(cx);
    timings::pass("object_copies::check", || object_copies::check(cx));
    crate::who_writes::after(cx, "object_copies::check");
    cx.copies_checked = true;
    timings::pass("fn_hiding::check", || {
        let sites = sites.map(|(uses, defs)| fn_hiding::Sites::found(cx, uses, defs));
        fn_hiding::check(cx, sites.unwrap_or_default())
    });
    crate::who_writes::after(cx, "fn_hiding::check");
    timings::pass("replaced_holders::check", || replaced_holders::check(cx));
    crate::who_writes::after(cx, "replaced_holders::check");
    timings::pass("gpu::check", || crate::gpu::check(cx));
    crate::who_writes::after(cx, "gpu::check");
    kept_const_reads::at_uses(cx);
    cx.module_slots = module_state::order(cx);
    // Over the std code the program has, in one context too (`lazy_std::program_walk`, #5128).
    timings::pass("module_state::check_locked_access", || {
        kept_rules::check_locked_access(cx)
    });
    crate::who_writes::after(cx, "module_state::check_locked_access");
}

/// The passes from `demote_local_closures` on: the ones whose errors may come from a held
/// closure or `const me = this` borrowing ([`retry_sharing`]). The instantiation sites it found, and
/// how many definitions there were then; `None` when the program is checked again anyway, or they were not
/// asked for ([`kept_calls`]).
fn ownership_passes(cx: &mut ctx::Ctx) -> Option<(Vec<(hir::DefId, inst_sites::Uses)>, usize)> {
    timings::pass("ownership::demote_local_closures", || {
        ownership::demote_local_closures(cx)
    });
    crate::who_writes::after(cx, "ownership::demote_local_closures");
    timings::pass("ownership::infer_local_async", || {
        ownership::infer_local_async(cx)
    });
    crate::who_writes::after(cx, "ownership::infer_local_async");
    if cx.rules.over() {
        return None;
    }
    timings::pass("ownership::infer_modes", || kept_rules::infer_modes(cx));
    crate::who_writes::after(cx, "ownership::infer_modes");
    if cx.rules.over() {
        return None;
    }
    let (before, at) = (error_count(cx), cx.diags.len());
    timings::pass("throws::infer_all", || throws::infer_all(cx));
    crate::who_writes::after(cx, "throws::infer_all");
    // What throws doesn't depend on what a closure borrows: another check that shares reports
    // the same.
    cx.throws_errors = error_count(cx) - before;
    // The program is checked again with the error types of function types written without
    // `throws` that this check found (`throws::fn_types`): the rest would be redone.
    if cx.fn_sites.again() {
        return None;
    }
    // It only reports, so not for a program checked again; its errors go before those of the throws.
    let known = cx.diags.len();
    timings::pass("ownership::check_crossing_changes", || {
        ownership::check_crossing_changes(cx)
    });
    crate::who_writes::after(cx, "ownership::check_crossing_changes");
    let crossing = cx.diags.split_off(known);
    cx.diags.splice(at..at, crossing);
    timings::pass("hooks::check_throws", || hooks::check_throws(cx));
    crate::who_writes::after(cx, "hooks::check_throws");
    crate::error_message::check_throws(cx);
    decorators::export_throws(cx);
    let mut calls = kept_calls::Way::of(cx);
    let uses = timings::pass("record_keys::check_instantiations", || {
        calls.first(cx, record_keys::check_instantiations)
    });
    crate::who_writes::after(cx, "record_keys::check_instantiations");
    let defs = cx.defs.len();
    timings::pass("json::check_json_types", || json::check_json_types(cx));
    crate::who_writes::after(cx, "json::check_json_types");
    calls.second(cx, uses.as_deref(), |cx, uses| {
        timings::pass("struct_tuples::check_instantiations", || {
            struct_tuples::check_instantiations(cx);
            struct_tuples::check_generic_bodies(cx, uses);
            struct_tuples::check_field_writes(cx, uses);
            struct_tuples::check_proxy_targets(cx, uses)
        });
        timings::pass("undefined_args::check_instantiations", || {
            undefined_args::check_instantiations(cx)
        });
    });
    timings::pass("ownership::check_leases", || ownership::check_leases(cx));
    crate::who_writes::after(cx, "ownership::check_leases");
    timings::pass("ownership::soften_moves", || ownership::soften_moves(cx));
    crate::who_writes::after(cx, "ownership::soften_moves");
    timings::pass("ownership::validate_moves", || {
        ownership::validate_moves(cx)
    });
    crate::who_writes::after(cx, "ownership::validate_moves");
    let moved = timings::pass("moves::check_all", || moves::check_all(cx));
    crate::who_writes::after(cx, "moves::check_all");
    timings::pass("ownership::clone_reused", || {
        ownership::clone_reused(cx, &moved.reused);
    });
    crate::who_writes::after(cx, "ownership::clone_reused");
    timings::pass("atomic_copies::check", || atomic_copies::check(cx));
    crate::who_writes::after(cx, "atomic_copies::check");
    timings::pass("thread_locals::check", || thread_locals::check(cx));
    crate::who_writes::after(cx, "thread_locals::check");
    timings::pass("ownership::box_cells", || {
        ownership::box_cells(cx, &moved.boxed);
        for (d, going) in moved.going {
            if let Some(hir::Def::Fn(f)) = &mut cx.defs[d.0 as usize] {
                f.let_go = going.settled(&f.body.locals);
            }
        }
    });
    crate::who_writes::after(cx, "ownership::box_cells");
    timings::pass("ownership::check_exclusive", || {
        kept_rules::check_exclusive(cx)
    });
    crate::who_writes::after(cx, "ownership::check_exclusive");
    if cx.rules.over() {
        return None;
    }
    timings::pass("ownership::check_boundaries", || {
        ownership::check_boundaries(cx)
    });
    crate::who_writes::after(cx, "ownership::check_boundaries");
    timings::pass("ownership::check_spawned_changes", || {
        ownership::check_spawned_changes(cx)
    });
    crate::who_writes::after(cx, "ownership::check_spawned_changes");
    timings::pass("ownership::check_changes_after_handover", || {
        ownership::check_changes_after_handover(cx)
    });
    crate::who_writes::after(cx, "ownership::check_changes_after_handover");
    let weak = timings::pass("ownership::check_locked", || kept_rules::check_locked(cx));
    crate::who_writes::after(cx, "ownership::check_locked");
    timings::pass("ownership::record_changed_captures", || {
        ownership::record_changed_captures(cx)
    });
    crate::who_writes::after(cx, "ownership::record_changed_captures");
    timings::pass("ownership::check_many_threads", || {
        ownership::check_many_threads(cx)
    });
    crate::who_writes::after(cx, "ownership::check_many_threads");
    timings::pass("weak_threads::check", || {
        crate::body::lazy_std::program_walk(cx, |cx| weak_threads::check(cx, weak))
    });
    crate::who_writes::after(cx, "weak_threads::check");
    Some((uses?, defs))
}
