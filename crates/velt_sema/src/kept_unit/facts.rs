//! What the program says besides its definitions, after an edit checked as a unit of its own: every
//! field of `hir::Program` either is taken from the unit's context, for facts of the edited
//! functions' own places, or must be what it was, since the other definitions' passes read it.

use std::hash::Hash;

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::body::recheck::Bodies;
use crate::ctx::Ctx;
use crate::defs::FnInfo;
use crate::hir::{DefId, PassMode, Program, TyId};

/// The facts of the program that the edit changed and other definitions read, if any. `done` is
/// the kept program's context as it was finished; both were cloned from one, and the sets and
/// lists only grow while bodies are checked and passes run, so their sizes tell. What an edit no
/// longer does stays noted, as a fact that holds is never wrong to keep.
pub(super) fn grown(cx: &Ctx, done: &Ctx) -> Option<String> {
    macro_rules! more {
        ($($what:literal: $($field:ident).+),* $(,)?) => {
            [$(($what, cx.$($field).+.len() > done.$($field).+.len())),*]
        };
    }
    macro_rules! other {
        ($($what:literal: $($field:ident).+),* $(,)?) => {
            [$(($what, cx.$($field).+ != done.$($field).+)),*]
        };
    }
    let sets = more! {
        "the implementations": impls,
        "the counted types": counted_objects,
        "the assigned types": assigned_objects,
        "the types disposed of by hand": disposed_explicitly,
        "the unset fields": unset_fields,
        "the types changed while held": changes_held,
        "the types whose writes run code": reaches_writes,
        "the bodies of glue": glue_bodies,
        "the functions for one processor": cpu_targets,
        "the generic methods called on interfaces": generic_called.on,
        "the generic methods called on parameters": generic_called.on_params,
        "the interfaces converted to others": generic_called.upcasts,
        "the generic function types": generic_fns.free_of_args,
        "the callbacks that take no lock": lock_free_callbacks,
        "the function types held as any": fn_views.made,
        "the C exports": c_exports,
        "the C functions": c_thunks,
        "the native callbacks": native_callbacks,
        "the readonly types": readonly_twins,
        "the branded types": brands,
        "the module state": kept_consts,
        "the hidden keys": added_hidden,
        "the freezable types": objects.freezable,
        "the frozen types": objects.frozen_found,
        "the types tested for being frozen": objects.is_frozen_types,
        "the class values": objects.class_values,
        "the object views": object_impls.views.accepted,
        "the types held as views": object_impls.views.targets,
        "the object types held as any": object_impls.sources,
        "the names called through any": method_facts.call_names,
        "the names read through any": method_facts.read_names,
        "the interface conversions": synth_ifaces.upcasts,
        "the types solved for errors": fn_sites.vars,
        "the functions built before": entries,
    };
    let flags = other! {
        "whether a generator is thrown into": gen_throw,
        "whether void members are kept": void_members_kept,
        "whether a slot holds nothing": nothing_slots,
        "whether records have no prototype": objects.null_proto_records,
        "whether records have accessors": objects.record_accessors,
        "whether constructors are read": objects.ctor_reads,
        "whether records are filled": objects.record_fills,
        "the writes that reach key orders": for_reload.dynamic_orders,
        "the methods called through any": for_reload.any_called_methods,
        "whether a generator is cast to any": any_generator_casts,
        "whether any is iterated": method_facts.any_iterated,
        "whether a proxy's reads throw": fn_sites.proxy_fields,
        "whether a refusal is caught": refusals_caught,
        "what is noted of functions built before": entry_facts,
    };
    let facts = sets.iter().chain(&flags);
    let changed: Vec<&str> = (facts.filter(|c| c.1).map(|c| c.0))
        .chain(answers(cx, done))
        .chain(super::fields::changed(cx, done))
        .collect();
    (!changed.is_empty()).then(|| changed.join(", "))
}

/// What the kept program's callers of edited function `d` read of its body, from the passes'
/// summaries ([`Ctx::has_later_unit`]), if it is another now than in `was`.
pub(super) fn tells_more(
    cx: &Ctx,
    (was, reached): &(
        crate::units::Summaries,
        std::sync::Arc<rustc_hash::FxHashSet<DefId>>,
    ),
    d: DefId,
) -> Option<&'static str> {
    // Field by field: a new one fails to build until it is decided here.
    let crate::units::Summaries {
        json_needs,
        senders,
        installers,
        // Asked as `reach_state`.
        state_facts: _,
        // Compared by `raised`.
        raised: _,
        // Of std's unit, as its check left them.
        typed_throws: _,
        proxy_bodies: _,
        shared_readers: _,
        member_readers: _,
        declared_modes: _,
        declared_now: _,
        trap_sites: _,
        copies: _,
        body_spans: _,
        copies_lens: _,
        left_out_calls: _,
        left_out_general: _,
        reads_direct_writes: _,
        generated_fns: _,
        host_fns: _,
        private_fns: _,
        shares_lock: _,
        // The definitions of the unit by kind, which an edit adds closures to at most.
        converted: _,
        methods_by_owner: _,
        subclasses: _,
        places: _,
        slots: _,
        closures: _,
        union_uses: _,
        // Which modules code names: they are all loaded (`reach_edited`).
        module_edges: _,
    } = &cx.unit_sums;
    let others = [
        (
            "which functions reach module state",
            cx.for_reload.reach_state.contains(&d) != reached.contains(&d),
        ),
        (
            "what is sent to a channel",
            senders.get(&d) != was.senders.get(&d),
        ),
        (
            "what is installed on the workers",
            installers.get(&d) != was.installers.get(&d),
        ),
        (
            "what a function needs of its type parameters",
            !json_needs.same(&was.json_needs, d),
        ),
    ];
    others.iter().find(|o| o.1).map(|o| o.0)
}

/// What a check asks once of all the program's bodies: asked again in a context whose bodies are
/// about to change.
pub(super) fn forget_answers(cx: &mut Ctx) {
    cx.cause_given.take();
    cx.any_reasons.take();
    cx.element_movers.take();
}

/// Of the answers [`forget_answers`] forgets that the kept check asked for, one that is another now.
fn answers(cx: &Ctx, done: &Ctx) -> Option<&'static str> {
    let cause = crate::names_cause::gives_cause;
    if done.cause_given.get().is_some_and(|c| *c != cause(cx)) {
        return Some("whether an error has a cause");
    }
    let reasons = |c: &Ctx| crate::names_errors::reasons(c).cloned();
    if done.any_reasons.get().is_some_and(|r| *r != reasons(cx)) {
        return Some("what Promise.any may be rejected with");
    }
    (done
        .element_movers
        .get()
        .is_some_and(|m| m != cx.element_movers()))
    .then_some("the functions that move elements")
}

/// Takes the facts of the edited functions' own places into the program `out`, whose others are
/// what they were ([`grown`]). What it says of an expression in one of the `bodies` as
/// they were goes first: another may be there now. Destructured field by field: a new field fails to build until it is
/// decided here.
pub(super) fn adopt(cx: &mut Ctx, out: &mut Program, bodies: &Bodies, gone: &[DefId]) {
    let Program {
        fn_shapes,
        super_calls,
        fresh_closures,
        fn_wrappers,
        closure_changes,
        decorators,
        arrow_defaults,
        literal_orders,
        live,
        weak_crossed,
        own_object_changes,
        // The definitions and types, put in place by the caller.
        types: _,
        defs: _,
        // The same as they were: `grown`, or made of what it compares.
        entry: _,
        impls: _,
        anon_shapes: _,
        union_shapes: _,
        counted_objects: _,
        assigned_objects: _,
        unset_fields: _,
        kept_closures: _,
        freezable: _,
        disposed_explicitly: _,
        changes_held: _,
        runs_code: _,
        code_written: _,
        code_writes_values: _,
        glue_bodies: _,
        null_proto_records: _,
        void_members_kept: _,
        record_fills: _,
        module_state: _,
        type_ops: _,
        any_impl: _,
        unknown: _,
        object: _,
        function: _,
        dyn_members: _,
        array_methods_open: _,
        any_call_names: _,
        generator_throw: _,
        nothing_slots: _,
        any_calls_throw: _,
        proxy_field_errors: _,
        any_generators: _,
        closes_delegates: _,
        upcasts: _,
        upcast_impls: _,
        cpu_targets: _,
        type_names: _,
        generic_dyn_methods: _,
        arg_free_generic_fns: _,
        extension_impls: _,
        dyn_bounds: _,
        lock_free_callbacks: _,
        unchecked: _,
        hooks_demanded: _,
        any_fn_views: _,
        object_views: _,
        generated: _,
        c_exports: _,
        c_callbacks: _,
        // `check` refuses an edit that adds one.
        key_orders: _,
        added_keys: _,
        extra_keys: _,
        extra_sources: _,
        any_rejecting: _,
        source_members: _,
        symbol_members: _,
        any_generator_casts: _,
        gives_cause: _,
        refusals_caught: _,
        entries: _,
        entry_facts: _,
        // `replace` refuses a program with code for the graphics card.
        gpu_code: _,
    } = out;
    let inside = |s: &Span| bodies.holds(s);
    fn_shapes.retain(|s, _| !inside(s));
    super_calls.retain(|s| !inside(s));
    fresh_closures.retain(|d, _| !cx.unit_glue.contains(d));
    fn_wrappers.retain(|d, _| !cx.unit_glue.contains(d));
    into(fn_shapes, &cx.fn_shapes);
    super_calls.extend(cx.super_calls.iter().copied());
    into(fresh_closures, &cx.generic_fns.fresh);
    closure_changes.retain(|d, _| !cx.unit_glue.contains(d) && !gone.contains(d));
    into(closure_changes, &cx.closure_changes);
    *own_object_changes = crate::program::own_object_changes(closure_changes.values());
    into(fn_wrappers, &cx.generic_fns.wrappers);
    into(decorators, &cx.decorator_uses);
    // A lint reads it, and nothing is lowered by it.
    weak_crossed.extend(cx.weak_crossed.iter().copied());
    // Std code the edited functions reach that the kept check checked for something else.
    if let Some(live) = live {
        live.extend(crate::body::lazy_std::live_now(cx));
    }
    // Of the edited places anew, the others twice, as an entry is one by its place.
    arrow_defaults.retain(|(s, ..)| !inside(s));
    arrow_defaults.append(&mut cx.arrow_defaults);
    arrow_defaults.sort_unstable_by_key(|(s, i, _)| (s.file.0, s.lo, s.hi, *i));
    arrow_defaults.dedup_by_key(|(s, i, _)| (*s, *i));
    literal_orders.retain(|(s, _)| !inside(s));
    literal_orders.append(&mut cx.literal_orders);
    literal_orders.sort_unstable_by_key(|(s, _)| (s.file.0, s.lo, s.hi));
    literal_orders.dedup();
}

/// Adds the entries of `from` to `to`.
fn into<K: Hash + Eq + Clone, V: Clone>(
    to: &mut std::collections::HashMap<K, V>,
    from: &FxHashMap<K, V>,
) {
    to.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
}

/// Gives the finished program `out` the deferred types the unit reduced, those not in `before`. The
/// first that `out` has reduced to another type, as text. (Asked once `cx` erases types as that
/// program was, which has its reductions erased: several of a check's may be one there.)
pub(super) fn reduce(
    cx: &mut Ctx,
    before: &rustc_hash::FxHashSet<TyId>,
    out: &mut Program,
) -> Option<String> {
    let reduced: Vec<_> = (cx.type_level.reduced.iter())
        .filter(|(t, _)| !before.contains(t))
        .map(|(t, r)| (*t, *r))
        .collect();
    for (t, r) in reduced {
        let (t, r) = (cx.erase_type(t), cx.erase_type(r));
        let was = *out.type_ops.entry(t).or_insert(r);
        if was != r {
            let [t, was, r] = [t, was, r].map(|t| cx.display(t));
            return Some(format!("`{t}`: {was}, now {r}"));
        }
    }
    None
}

/// Are the object types widened (`crate::layout_merge`) those of the kept program?
pub(super) fn same_layouts(cx: &Ctx, done: &Ctx) -> bool {
    let used = |c: &Ctx| -> std::collections::BTreeSet<DefId> {
        let families = c.objects.layouts.families.iter();
        families.filter(|f| f.1.used).map(|f| *f.0).collect()
    };
    used(cx) == used(done) && cx.object_impls.widen.widened == done.object_impls.widen.widened
}

/// Every function's parameters taken as `before` has them, as a cold check of the bodies reads them:
/// how they are passed is found after all bodies. What they were found to be, to set again
/// ([`set_modes`]); the `edited` functions start from `before` as a whole.
pub(super) fn written_modes(
    cx: &mut Ctx,
    before: &Ctx,
    edited: &[DefId],
) -> Vec<(DefId, Vec<PassMode>)> {
    let mut settled = vec![];
    for i in 0..before.info.len() {
        let d = DefId(i as u32);
        let (Some(now), Some(was)) = (cx.try_fn(d), before.try_fn(d)) else {
            continue;
        };
        if modes(now).eq(modes(was)) || edited.contains(&d) {
            continue;
        }
        let (found, written) = (modes(now).collect(), modes(was).collect::<Vec<_>>());
        set_modes(cx.fn_info_mut(d), &written);
        settled.push((d, found));
    }
    settled
}

fn modes<'a>(f: &'a FnInfo) -> impl Iterator<Item = PassMode> + 'a {
    let this = f.this.iter().map(|t| t.mode);
    this.chain(f.params.iter().map(|p| p.mode))
}

/// The modes of `f`'s `this` and parameters are `to`.
pub(super) fn set_modes(f: &mut FnInfo, to: &[PassMode]) {
    let this = f.this.iter_mut().map(|t| &mut t.mode);
    let all = this.chain(f.params.iter_mut().map(|p| &mut p.mode));
    all.zip(to).for_each(|(m, to)| *m = *to);
}
