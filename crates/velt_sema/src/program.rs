//! The checked context turned into the HIR program (step 6 of `crate`), and a debug check that a
//! clone of the context builds the same program (`VELT_SEMA_CLONE_CHECK`, below). The dev host
//! will keep a clone of the checked context to check edited bodies again in
//! (docs/internals/design/dev-warm-front-end.md step 3, "C. A kept checking context"); what a
//! clone shares with the original is listed on [`Ctx`].
//!
//! What the check shows is narrow: the clone holds everything the finishing steps read, and
//! nothing those steps change is shared between the clone and the original. It doesn't show that
//! a clone is independent in general: state shared through a cache keyed by `TyId` would pass it,
//! because both builds intern the same types in the same order. A body checked again in a clone
//! needs a check of its own (the design note, C3).

use velt_common::Diagnostics;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::generated::bind::Bound;
use crate::type_level;
use crate::{anon, any, body, collect, ctx, finalize, hir, layout_merge, module_state, readonly};

/// With this variable set, every program is also built from a clone of the checked context and
/// compared with the one built from the context itself: a difference is an internal error that
/// names the part that differs and shows where, from both sides.
pub(crate) const CLONE_CHECK_ENV: &str = "VELT_SEMA_CLONE_CHECK";

/// The program of a check that reported no error: its definitions built and finished. `ends`: what it
/// doesn't have of the context isn't freed ([`crate::CheckOptions::ends`]).
pub(crate) fn build_checked(
    mut cx: Ctx,
    entry: Option<hir::DefId>,
    generated: Bound,
    ends: bool,
) -> (hir::Program, Diagnostics) {
    crate::object_copies::lost_writes::warn(&mut cx);
    if gives_none(&cx) {
        return (hir::Program::default(), reported(cx, entry, generated));
    }
    if declared_alone(&cx) {
        return declared_program(cx, entry, generated);
    }
    if std::env::var_os(CLONE_CHECK_ENV).is_none() {
        // In a debug compiler each build sees that `velt check` would report the same.
        let reports = (cfg!(debug_assertions) && asks_nothing(&cx)).then_some(cx.diags.len());
        finalize::known_reports::begin();
        let out = build(cx, entry, generated, ends);
        if let Some(before) = reports {
            assert_eq!(
                out.1.len() - before,
                finalize::known_reports::count(),
                "ICE: making this program reports what a check that makes none doesn't look for: \
                 let `finalize::check_slots` find it, or name its programs in \
                 `program::asks_nothing`"
            );
        }
        return out;
    }
    let twin = build(cx.clone(), entry, generated.clone(), ends);
    let out = build(cx, entry, generated, ends);
    if let Some(what) = differs(&out, &twin) {
        panic!("ICE: a clone of the checked context built another program: {what}");
    }
    out
}

/// What differs between two programs: the first part (a field of the program, or the
/// diagnostics) whose contents differ, maps and sets compared without their order, with the text
/// of each side around the first difference.
fn differs(a: &(hir::Program, Diagnostics), b: &(hir::Program, Diagnostics)) -> Option<String> {
    let ((pa, da), (pb, db)) = (a, b);
    let mut pa = parts(pa);
    let mut pb = parts(pb);
    pa.push(("diagnostics", format!("{da:?}")));
    pb.push(("diagnostics", format!("{db:?}")));
    let (x, y) = pa.iter().zip(&pb).find(|(x, y)| x.1 != y.1)?;
    let (from, to) = around_difference(&x.1, &y.1);
    Some(format!("{}\n  context: …{from}…\n  clone:   …{to}…", x.0))
}

/// The text of `a` and of `b` around the first character where they differ: up to `SHOWN` bytes
/// before it and after it, on character boundaries.
pub(crate) fn around_difference<'s>(a: &'s str, b: &'s str) -> (&'s str, &'s str) {
    const SHOWN: usize = 150;
    let at = (a.char_indices().zip(b.chars()))
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i);
    let window = |s: &'s str| {
        let mut lo = at.saturating_sub(SHOWN);
        while !s.is_char_boundary(lo) {
            lo -= 1;
        }
        let mut hi = (at + SHOWN).min(s.len());
        while !s.is_char_boundary(hi) {
            hi += 1;
        }
        &s[lo..hi]
    };
    (window(a), window(b))
}

/// The contents of each field of a program, as text. Destructured field by field: a new field
/// fails to build until it is compared here.
fn parts(p: &hir::Program) -> Vec<(&'static str, String)> {
    fn one(x: impl std::fmt::Debug) -> String {
        format!("{x:?}")
    }
    fn set<T: std::fmt::Debug>(xs: impl IntoIterator<Item = T>) -> String {
        let mut v: Vec<String> = xs.into_iter().map(|x| format!("{x:?}")).collect();
        v.sort_unstable();
        v.join("\n")
    }
    let hir::Program {
        types,
        defs,
        entry,
        impls,
        anon_shapes,
        union_shapes,
        union_templates,
        counted_objects,
        assigned_objects,
        unset_fields,
        kept_closures,
        freezable,
        disposed_explicitly,
        changes_held,
        closure_changes,
        runs_code,
        code_written,
        code_writes_values,
        weak_crossed,
        glue_bodies,
        null_proto_records,
        void_members_kept,
        own_object_changes,
        record_fills,
        fn_shapes,
        module_state,
        type_ops,
        any_impl,
        unknown,
        object,
        function,
        throwing_ops,
        tested_reads,
        super_calls,
        dyn_members,
        array_methods_open,
        any_call_names,
        read_first,
        std_noted,
        generator_throw,
        nothing_slots,
        any_calls_throw,
        refusals_caught,
        proxy_field_errors,
        any_generators,
        any_generator_casts,
        closes_delegates,
        gives_cause,
        upcasts,
        upcast_impls,
        cpu_targets,
        type_names,
        generic_dyn_methods,
        arg_free_generic_fns,
        fresh_closures,
        extension_impls,
        dyn_bounds,
        lock_free_callbacks,
        ends_uncaught,
        viewless_callbacks,
        gpu_code,
        unchecked,
        named_errors,
        entries,
        entry_facts,
        hooks_demanded,
        live,
        any_fn_views,
        object_views,
        generated,
        decorators,
        c_exports,
        c_callbacks,
        key_orders,
        literal_orders,
        arrow_defaults,
        fn_wrappers,
        added_keys,
        extra_keys,
        whole_copies,
        extra_sources,
        any_rejecting,
        any_held,
        source_members,
        symbol_members,
    } = p;
    let n = types.len() as u32;
    let kinds: Vec<_> = (0..n).map(|t| types.kind(hir::TyId(t))).collect();
    vec![
        ("types", one(kinds)),
        ("defs", one(defs)),
        ("entry", one(entry)),
        ("impls", one(impls)),
        ("anon_shapes", set(anon_shapes)),
        ("union_shapes", set(union_shapes)),
        ("union_templates", set(union_templates)),
        ("counted_objects", one(counted_objects)),
        ("assigned_objects", set(assigned_objects)),
        ("unset_fields", set(unset_fields)),
        ("kept_closures", set(kept_closures)),
        ("freezable", set(freezable)),
        ("disposed_explicitly", set(disposed_explicitly)),
        ("changes_held", set(changes_held)),
        ("closure_changes", set(closure_changes)),
        ("runs_code", set(runs_code)),
        ("code_written", set(code_written)),
        ("code_writes_values", one(code_writes_values)),
        ("weak_crossed", set(weak_crossed)),
        ("glue_bodies", set(glue_bodies)),
        ("null_proto_records", one(null_proto_records)),
        ("void_members_kept", one(void_members_kept)),
        ("own_object_changes", one(own_object_changes)),
        ("record_fills", one(record_fills)),
        ("fn_shapes", set(fn_shapes)),
        ("module_state", one(module_state)),
        ("type_ops", set(type_ops)),
        ("any_impl", one((any_impl, unknown, object, function))),
        ("throwing_ops", set(throwing_ops)),
        ("tested_reads", set(tested_reads)),
        ("super_calls", set(super_calls)),
        ("dyn_members", one(dyn_members.as_ref().map(set))),
        ("array_methods_open", one(array_methods_open)),
        (
            "any_call_names",
            one((any_call_names, read_first, std_noted)),
        ),
        ("generator_throw", one((generator_throw, nothing_slots))),
        (
            "any_calls_throw",
            one((any_calls_throw, proxy_field_errors, refusals_caught)),
        ),
        ("any_generators", one(any_generators)),
        ("any_generator_casts", one(any_generator_casts)),
        ("closes_delegates", one(closes_delegates)),
        ("gives_cause", one(gives_cause)),
        ("upcasts", set(upcasts)),
        ("upcast_impls", set(upcast_impls)),
        ("cpu_targets", set(cpu_targets)),
        ("type_names", set(type_names)),
        ("generic_dyn_methods", set(generic_dyn_methods)),
        ("arg_free_generic_fns", set(arg_free_generic_fns)),
        ("fresh_closures", set(fresh_closures)),
        ("extension_impls", set(extension_impls)),
        ("dyn_bounds", set(dyn_bounds)),
        ("lock_free_callbacks", set(lock_free_callbacks)),
        ("ends_uncaught", set(ends_uncaught)),
        ("viewless_callbacks", set(viewless_callbacks)),
        ("gpu_code", one(gpu_code)),
        ("unchecked", set(unchecked)),
        ("named_errors", set(named_errors)),
        ("entry_facts", one(entry_facts)),
        (
            "entries",
            one({
                let mut e: Vec<_> = entries.iter().collect();
                e.sort_unstable();
                e
            }),
        ),
        ("hooks_demanded", one(hooks_demanded)),
        ("live", one(live.as_ref().map(set))),
        ("any_fn_views", one((any_fn_views, object_views))),
        ("generated", set(generated)),
        ("decorators", set(decorators)),
        ("c_exports", one(c_exports)),
        ("c_callbacks", one(c_callbacks)),
        ("key_orders", one(key_orders)),
        ("literal_orders", one(literal_orders)),
        ("arrow_defaults", one(arrow_defaults)),
        ("fn_wrappers", set(fn_wrappers)),
        ("added_keys", one(added_keys)),
        ("extra_keys", one(extra_keys)),
        ("whole_copies", set(whole_copies)),
        ("extra_sources", one(extra_sources)),
        ("any_rejecting", one(any_rejecting)),
        ("any_held", one(any_held)),
        ("source_members", one(source_members)),
        ("symbol_members", one(symbol_members)),
    ]
}

/// [`build_checked`] without the clone check.
fn build(
    mut cx: Ctx,
    entry: Option<hir::DefId>,
    mut generated: Bound,
    ends: bool,
) -> (hir::Program, Diagnostics) {
    body::lazy_std::walk_throws(&mut cx);
    let (mut unchecked, heads) = finalize::build_defs(&mut cx);
    unchecked.extend(body::lazy_std::units_unreached_hooks(&mut cx));
    unchecked.retain(|d| !cx.entries.contains_key(d));
    unchecked.extend(body::lazy_std::unasked_tag_text(&mut cx));
    let built = cx.info.len();
    let hooks_demanded = body::lazy_std::hooks_demanded(&mut cx);
    let union_templates = cx.union_templates();
    finalize::build_late_adts(&mut cx, built);
    layout_merge::merge(&mut cx);
    // Nothing lowers a check's program: the std definitions it never read stay unread.
    if cx.lazy.check_only && cx.units_stage == crate::units::Stage::App {
        crate::units::declared::read(&cx);
        cx.defs.absent_unread();
    }
    // Nor does anything read its functions' code from here on: what a check asks of the program
    // (its C declarations and libraries) is in the declarations. Without it the passes below,
    // which write down what lowering reads of the code, have nothing to go through.
    let declared_only = cx.lazy.check_only && std::env::var_os("VELT_STD_SUMMARY").is_none();
    if declared_only {
        body::lazy_std::leave_out_code(&mut cx);
    }
    cx.pair_literal_views();
    let instances: Vec<_> = generated.keys().cloned().collect();
    crate::timings::pass("key_order_seen", || {
        crate::key_order_seen::forget_unseen(&mut cx, &instances)
    });
    let type_names = readonly::erase(&mut cx, &mut generated);
    let erased = cx.info.len();
    let instances = crate::key_order_shapes::shape_orders(&cx, &cx.key_orders);
    cx.key_orders.extend(instances);
    cx.debug_distinct_variants();
    let module_state = match declared_only {
        true => None,
        false => {
            let state = module_state::build(&mut cx, entry);
            unchecked.extend(module_state::without_slot(&mut cx));
            state
        }
    };
    let type_ops = type_level::lowered_ops(&mut cx);
    let dyn_members = any::dyn_members(&mut cx);
    let (array_methods_open, any_call_names) = body::expr::proxy_method_values::finish(&mut cx);
    let closes_delegates = crate::delegate_close::finish(&mut cx, &any_call_names);
    let gives_cause = crate::names_cause::gives_cause(&cx);
    let (upcasts, upcast_impls) = cx.upcast_tables();
    let extension_impls = collect::ext_impls::hir_bounds(&cx);
    let dyn_bounds = collect::ext_impls::dyn_bounds(&mut cx);
    let live = match declared_only {
        true => None,
        false => body::lazy_std::live_defs(&mut cx, &unchecked),
    };
    let read_first = crate::read_first::names(
        &mut cx,
        &any_call_names,
        dyn_members.as_ref().map(|m| m.iter()),
    );
    let mut any_call_names = any_call_names;
    let std_noted = body::lazy_std::all_noted(&cx);
    any_call_names.extend(body::lazy_std::program_notes(&cx));
    let any_calls_throw = cx.any_calls_flagged();
    let proxy_field_errors = cx.fn_sites.proxy_fields;
    let any_generators = cx.any_generators();
    let any_generator_casts = cx.any_generator_casts;
    let any_rejecting = (std::mem::take(&mut cx.fn_sites.rejecting).into_iter())
        .map(|t| cx.erase_type(t))
        .collect();
    let any_held = match cx.ty.table.one_error {
        Some(_) => crate::any_held::held(&mut cx, dyn_members.as_ref()),
        None => None,
    };
    let any_held = any_held.map(|ts| {
        let mut ts: Vec<_> = ts.into_iter().map(|t| cx.erase_type(t)).collect();
        ts.sort_unstable_by_key(|t| t.0);
        ts.dedup();
        ts
    });
    let c_callbacks = c_callbacks(&cx);
    let string_sites = cx.string_sites();
    let code_written = crate::ownership::code_written(&cx);
    let mut extended = crate::extra_keys::extended(&mut cx);
    let (extra_keys, extra_sources) =
        crate::extra_keys::program_types(&mut cx, &hooks_demanded, &mut extended);
    let whole_copies = std::mem::take(&mut cx.whole.methods);
    let source_members = match (&dyn_members, extra_keys.is_empty()) {
        (Some(m), false) => crate::extra_keys::source_members(&cx, m, &extra_keys),
        _ => vec![],
    };
    let symbol_members = match cx.objects.record_fills {
        true => cx.symbol_members().to_vec(),
        false => vec![],
    };
    let named_errors = cx.hook_errors();
    // The walks above substitute the arguments of the types they reach, which interns records
    // no code has (#4883): they get their definitions too.
    finalize::build_late_adts(&mut cx, built);
    finalize::erase_late_adts(&mut cx, erased);
    // After them: the objects of one may keep the keys their type lacks (`extra_keys`), and lowering,
    // which finds a shape's definition here, would take a generic one's instance for it, whose
    // objects don't (#7591).
    let anon_shapes = anon::concrete_shapes(&cx);
    let union_shapes = anon::concrete_unions(&cx);
    let gpu_made = match cx.std_def(velt_common::std_hook!(gpu_code_of)) {
        Some(ctx::Item::Def(d)) => Some(d),
        _ => None,
    };
    let gpu_printed = std::mem::take(&mut cx.gpu.printed);
    let kept_closures = crate::ownership::kept_closures(&cx);
    let ends_uncaught = crate::throws::common::ends_uncaught(&cx);
    // By units std's unit has recorded the closures of all of std: those the program doesn't have
    // would make it report where it has nothing to report.
    let mut closure_changes = std::mem::take(&mut cx.closure_changes);
    closure_changes.retain(|&d, _| crate::body::lazy_std::walks(&cx, d));
    let said = cfg!(debug_assertions).then(|| crate::static_tables::said(&cx));
    let ctx::Ctx {
        ty,
        info,
        scopes,
        unit_sums,
        defs,
        diags,
        impls,
        counted_objects,
        assigned_objects,
        disposed_explicitly,
        unset_fields,
        changes_held,
        reaches_writes,
        weak_crossed,
        glue_bodies,
        objects,
        any,
        gen_throw,
        void_members_kept,
        throwing_ops,
        tested_reads,
        super_calls,
        cpu_targets,
        generic_called,
        generic_fns,
        lock_free_callbacks,
        viewless_callbacks,
        fn_views,
        fn_shapes,
        object_impls,
        ..
    } = cx;
    if declared_only || ends {
        std::mem::forget((info, scopes, unit_sums));
    }
    let any_fn_views = fn_views.into_program();
    let object_views = (object_impls.views).into_program(extended, string_sites);
    let own_object_changes = (closure_changes.values()).any(|(alone, changes)| {
        *alone && !changes.is_empty() && changes.iter().all(|(name, _)| name == "this")
    });
    let mut program = hir::Program {
        own_object_changes,
        types: ty.table,
        defs: defs.into_program().with_heads(heads),
        entry,
        impls,
        anon_shapes,
        union_shapes,
        union_templates,
        counted_objects,
        assigned_objects,
        unset_fields,
        kept_closures,
        freezable: objects.freezable.iter().copied().collect(),
        disposed_explicitly,
        changes_held,
        closure_changes,
        runs_code: reaches_writes.into_iter().collect(),
        code_written: code_written.classes.into_iter().collect(),
        code_writes_values: code_written.values,
        weak_crossed,
        glue_bodies,
        fn_shapes,
        null_proto_records: objects.null_proto_records,
        void_members_kept,
        record_fills: objects.record_fills,
        module_state,
        type_ops,
        any_impl: any.and_then(|a| a.imp),
        unknown: any.and_then(|a| a.imp.map(|_| a.unknown)),
        object: any.and_then(|a| a.imp.map(|_| a.object)),
        function: any.and_then(|a| a.imp.map(|_| a.function)),
        dyn_members: dyn_members.map(|m| m.into_iter().collect()),
        array_methods_open,
        any_call_names,
        read_first,
        std_noted,
        generator_throw: gen_throw,
        nothing_slots: cx.nothing_slots,
        any_calls_throw,
        refusals_caught: cx.refusals_caught,
        proxy_field_errors,
        any_generators,
        any_generator_casts,
        closes_delegates,
        gives_cause,
        throwing_ops,
        tested_reads,
        super_calls,
        upcasts,
        upcast_impls,
        cpu_targets,
        type_names,
        generic_dyn_methods: generic_called.names().collect(),
        arg_free_generic_fns: generic_fns.free_of_args.into_iter().collect(),
        fresh_closures: generic_fns.fresh.into_iter().collect(),
        fn_wrappers: generic_fns.wrappers.into_iter().collect(),
        extension_impls,
        dyn_bounds,
        lock_free_callbacks,
        ends_uncaught: ends_uncaught.into_iter().collect(),
        viewless_callbacks,
        gpu_code: vec![],
        unchecked,
        named_errors,
        entries: std::mem::take(&mut cx.entries).into_iter().collect(),
        entry_facts: std::mem::take(&mut cx.entry.facts),
        hooks_demanded,
        live: live.map(|l| l.into_iter().collect()),
        any_fn_views,
        object_views,
        generated,
        decorators: std::mem::take(&mut cx.decorator_uses).into_iter().collect(),
        c_callbacks,
        c_exports: std::mem::take(&mut cx.c_exports),
        key_orders: {
            let mut k = std::mem::take(&mut cx.key_orders);
            k.sort_unstable();
            k.dedup();
            k
        },
        extra_keys,
        whole_copies,
        extra_sources,
        any_rejecting,
        any_held,
        source_members,
        symbol_members,
        added_keys: {
            let mut k = cx.added_hidden.clone();
            k.sort_unstable();
            k
        },
        arrow_defaults: {
            let mut l = std::mem::take(&mut cx.arrow_defaults);
            l.sort_unstable_by_key(|(s, i, _)| (s.file.0, s.lo, s.hi, *i));
            l.dedup_by_key(|(s, i, _)| (*s, *i));
            l
        },
        literal_orders: {
            let mut l = std::mem::take(&mut cx.literal_orders);
            l.sort_unstable_by_key(|(s, _)| (s.file.0, s.lo, s.hi));
            l.dedup();
            l
        },
    };
    if let Some(said) = said {
        said.check(&program);
    }
    crate::gpu::fill(&mut program, gpu_made, &gpu_printed);
    crate::call_copies::run(&mut program);
    sort_c_exports(&mut program);
    (program, diags)
}

/// The diagnostics of a check whose program nobody reads ([`gives_none`]), with what making it
/// reports, and none made. A debug compiler makes it too, from the context as it was before, and
/// sees that it reports the same.
fn reported(mut cx: Ctx, entry: Option<hir::DefId>, generated: Bound) -> Diagnostics {
    let whole = cfg!(debug_assertions).then(|| (cx.clone(), generated.clone()));
    crate::timings::mark("mark: no program made");
    body::lazy_std::walk_throws(&mut cx);
    finalize::check_slots(&mut cx);
    let diags = std::mem::take(&mut cx.diags);
    // The command ends with the check: nothing is freed.
    std::mem::forget((cx, generated));
    if let Some((cx, generated)) = whole {
        let (_, made) = build(cx, entry, generated, false);
        assert_eq!(
            format!("{made:?}"),
            format!("{diags:?}"),
            "ICE: a check that makes no program reports something else than one that makes it"
        );
    }
    diags
}

/// Is the program of this check made for nobody? Nothing lowers it (`CheckOptions::check_only`), and
/// what a check asks of one is how the program and its packages declare what comes from outside: C
/// functions, variables and constants, and `declare function`s. Std's own are read by `velt native
/// headers --std` alone, which asks for the program as a build does. With none of those,
/// only what making it reports is left to find ([`finalize::check_slots`]). A new report of a
/// pass of [`build`] has to be found there too, or its programs named in [`asks_nothing`]: a debug
/// compiler stops at the first build ([`build_checked`]) or check ([`reported`]) that shows it isn't.
fn gives_none(cx: &Ctx) -> bool {
    let asked = |var: &str| std::env::var_os(var).is_some();
    cx.lazy.check_only && !asked("VELT_STD_SUMMARY") && !asked("VELT_STD_KEEPS") && asks_nothing(cx)
}

/// Is the program of this check made only for what the packages in its unit declare without code
/// (`units::declared`)? Then [`declared_program`] is all of it that anybody reads.
fn declared_alone(cx: &Ctx) -> bool {
    let asked = |var: &str| std::env::var_os(var).is_some();
    cx.lazy.check_only
        && !asked("VELT_STD_SUMMARY")
        && !asked("VELT_STD_KEEPS")
        && !cx.unit_sums.declared.is_empty()
        && own_asks_nothing(cx)
}

/// The program of a check that only the declarations of its unit's packages ask for ([`declared_alone`]): the types,
/// and those definitions as the unit has them. A check compares them with their headers and reads their constants
/// there (veltc `native`), and reads nothing else of a program. The diagnostics are [`reported`]'s.
fn declared_program(
    mut cx: Ctx,
    entry: Option<hir::DefId>,
    generated: Bound,
) -> (hir::Program, Diagnostics) {
    let whole = cfg!(debug_assertions).then(|| (cx.clone(), generated.clone()));
    body::lazy_std::walk_throws(&mut cx);
    finalize::check_slots(&mut cx);
    let diags = std::mem::take(&mut cx.diags);
    let mut at = vec![hir::ABSENT; cx.info.len()];
    let mut kept = Vec::with_capacity(cx.unit_sums.declared.len());
    for d in &cx.unit_sums.declared {
        if let Some(def) = &cx.defs[d.0 as usize] {
            at[d.0 as usize] = kept.len() as u32;
            kept.push(def.clone());
        }
    }
    let program = hir::Program {
        types: std::mem::take(&mut cx.ty.table),
        defs: hir::Defs::with_absent(kept, at),
        ..hir::Program::default()
    };
    // The command ends with the check: nothing is freed.
    std::mem::forget((cx, generated));
    // A debug compiler makes the whole program too, and sees that it reports the same.
    if let Some((cx, generated)) = whole {
        let (_, made) = build(cx, entry, generated, false);
        assert_eq!(
            format!("{made:?}"),
            format!("{diags:?}"),
            "ICE: a check that makes only what its packages declare reports something else than one that makes the program"
        );
    }
    (program, diags)
}

/// [`gives_none`], for what the program is.
fn asks_nothing(cx: &Ctx) -> bool {
    // What a package in the unit declares has its definition there, made when the unit was: the list says it.
    cx.unit_sums.declared.is_empty() && own_asks_nothing(cx)
}

/// [`asks_nothing`], but for what the unit's packages declare.
fn own_asks_nothing(cx: &Ctx) -> bool {
    // Making it reports these two: a type that tuples with an array rest make two of
    // (`array_rest::instances`), and an implementation made for an interface with optional members
    // that doesn't fit (`Ctx::upcast_tables`).
    let upcasts = &cx.synth_ifaces.upcasts;
    if !cx.ty.array_rests.is_empty() || upcasts.iter().any(|&(_, b)| cx.partial_of(b).is_some()) {
        return false;
    }
    let base = cx.unit_base as usize;
    let of_std = |i: usize| match (i < base).then(|| cx.unit_sums.places.get(i)).flatten() {
        // Told without reading it, which decodes it. An enum has no module, and declares nothing.
        Some((_, m)) => m == crate::units::NO_MODULE || cx.modules[m as usize].is_std,
        None => false,
    };
    !(0..cx.info.len())
        .filter(|&i| !of_std(i))
        .any(|i| match &cx.info[i] {
            // One with a body has its definition: the others are declared (`finalize::fixed_def`).
            DefInfo::Fn(f) => !cx.modules[f.module].is_std && !cx.defs.holds(i),
            // A C constant is an error in std, too.
            DefInfo::Global(g) => {
                g.c_const.is_some() || g.c_global.is_some() && !cx.modules[g.module].is_std
            }
            _ => false,
        })
}

/// The program's `@export` functions in a fixed order, whatever order they were checked in: std's
/// are checked when a module is added, which is earlier when a signature's `typeof f` checks
/// `f`'s body early (#6407), and the program's code is the same either way. The program's own
/// come first, in the order they are declared; then std's, by their functions' names, which start
/// with their modules' paths (a std module's file number depends on when it was loaded). The
/// index an `exportedAddress(f)` holds (`Intrinsic::ExportedAddress`) follows.
fn sort_c_exports(p: &mut hir::Program) {
    let keys: Vec<_> = (p.c_exports.iter())
        .map(|e| {
            let name = match p.def(e.def) {
                hir::Def::Fn(f) => f.name.clone(),
                _ => String::new(),
            };
            match name.starts_with("std/") {
                false => (false, e.span.file, e.span.lo, String::new()),
                true => (true, Default::default(), 0, name),
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..p.c_exports.len()).collect();
    order.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
    if order.iter().enumerate().all(|(i, &o)| i == o) {
        return;
    }
    let mut new_index = vec![0u128; order.len()];
    for (n, &o) in order.iter().enumerate() {
        new_index[o] = n as u128;
    }
    let mut old: Vec<Option<hir::CExport>> = std::mem::take(&mut p.c_exports)
        .into_iter()
        .map(Some)
        .collect();
    p.c_exports = (order.iter())
        .map(|&o| {
            old[o]
                .take()
                .expect("ICE: sort_c_exports: an export taken twice")
        })
        .collect();
    for (_, d) in p.defs.present_mut() {
        let hir::Def::Fn(f) = d else {
            continue;
        };
        crate::visit::exprs_mut(&mut f.body.block, &mut |e| {
            let hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::ExportedAddress),
                args,
            } = &mut e.kind
            else {
                return;
            };
            if let [hir::Expr {
                kind: hir::ExprKind::Lit(hir::Lit::Int(i)),
                ..
            }] = &mut args[..]
            {
                *i = velt_common::U128::new(new_index[i.get() as usize]);
            }
        });
    }
}

/// Does the program hand C Velt code to call: an `@export`, a `CFunction` conversion or a
/// `NativeCallback` outside std (`Program::c_callbacks`)?
fn c_callbacks(cx: &Ctx) -> bool {
    let user = |d: hir::DefId| match cx.info.get(d.0 as usize) {
        Some(crate::defs::DefInfo::Fn(f)) => cx.modules.get(f.module).is_some_and(|m| !m.is_std),
        _ => false,
    };
    cx.c_exports.iter().any(|e| user(e.def))
        || cx.c_thunks.iter().any(|&(d, _)| user(d))
        || !cx.native_callbacks.is_empty()
}

#[cfg(test)]
mod tests {
    use super::around_difference;

    #[test]
    fn the_message_shows_both_sides_at_the_first_difference() {
        let a = format!("{}Adt(7){}", "x".repeat(400), "y".repeat(400));
        let b = format!("{}Adt(8){}", "x".repeat(400), "y".repeat(400));
        let (from, to) = around_difference(&a, &b);
        assert!(from.contains("Adt(7)") && to.contains("Adt(8)"));
        assert!(from.len() <= 301 && to.len() <= 301);
        // A difference in length only, and multi-byte characters at the window's edges.
        let (from, to) = around_difference("ééé", "éééé");
        assert_eq!((from, to), ("ééé", "éééé"));
    }
}
