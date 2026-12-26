//! What a kept function has to do with each field of [`Cx`]. A field is a line here, or the test
//! doesn't compile: a fact of the program that a function goes by without asking, or leaves without
//! telling, makes a wrong program after an edit, which no program without one shows.

use crate::lower::Cx;

/// How a kept function comes by a field, or gives it back.
enum By {
    /// Those who read it ask these questions (keep/again.rs).
    Asked(&'static str),
    /// A function taken tells it again, as these facts (keep/take.rs).
    Told(&'static str),
    /// Each part of it is asked or told, which its type sees to.
    Each(&'static str),
    /// An option of the build, which its store is for (veltc kept_scope.rs).
    Option,
    /// A function that adds to it is not kept (`Cx::errors_found`).
    Refused,
    /// Neither: why.
    Pass(&'static str),
}

/// Questions that no later build has an answer to: who asks one is lowered every time.
const UNANSWERED: [&str; 2] = ["std_fn", "called_fn"];

macro_rules! fields {
    ($($field:ident: $by:expr,)*) => {
        const FIELDS: &[(&str, By)] = &[$((stringify!($field), $by)),*];

        #[allow(dead_code)]
        fn each_field_has_a_line(cx: Cx) {
            let Cx { $($field: _),* } = cx;
        }
    };
}

use By::{Asked, Each, Option, Pass, Refused, Told};

fields! {
    hir: Each("every table, set and list of the program is behind a type whose reads are questions (whole.rs); the lists are only given for an `Overview` (record.rs)"),
    beside: Pass("the pass lowered before, compared in tests alone"),
    keeper: Pass("the kept functions themselves"),
    anew: Pass("the work left"),
    not_kept: Pass("the work left"),
    works: Pass("what each function is built for: its number's name (keep/names.rs)"),
    built_last: Pass("what each function is built for: its number's name (keep/names.rs)"),
    unnoted: Pass("functions with a mark: they are not kept"),
    prelude_proxy: Asked("prelude_proxy_ty"),
    view_fn: Asked("view_fn"),
    nothing_carrier: Asked("nothing_carrier"),
    fn_views: Asked("fn_view"),
    keeps_roots: Asked("keeps_this"),
    link_slots: Asked("disposed_link_slot"),
    std_fns: Asked("std_fn"),
    prelude_defs: Asked("never_made no_cause class_named class_loaded fn_named method_named"),
    weak_targets: Asked("slot_target"),
    refs: Asked("held_fns referring_closures refers"),
    to_primitive_classes: Asked("has_primitives primitive_below"),
    any_call_unions: Asked("generic_union_boxed"),
    never_taken: Asked("never_taken"),
    cell_checks: Option,
    executor_object: Option,
    entries: Option,
    heap_hooks: Option,
    heap_checks: Option,
    target: Option,
    cpu_checks: Asked("cpu_check"),
    native_threads: Option,
    unavailable: Refused,
    unreduced: Refused,
    rest_closures: Asked("rest_closure"),
    instance_errors: Refused,
    c_clashes: Refused,
    c_symbols: Told("c_fn"),
    c_globals: Pass("a static per C variable: named (keep/statics.rs), or its function is not kept"),
    jit: Option,
    c_clashes_reported: Pass("one error for each: beside `c_clashes`"),
    ffi_hooks: Asked("ffi_hook"),
    std_calls: Pass("where a call of std reaches `unavailable`: a program that has one is not built"),
    reg_slot_agg: Pass("a layout, named by what it holds (keep/names.rs)"),
    no_await_steps: Asked("no_await_steps"),
    entry_no_steps: Asked("entry_no_steps"),
    facts_only: Pass("the last pass is kept: whether a body is finished"),
    may_sketch: Asked("sketches"),
    sketched: Pass("a count for `VELT_LOWER_PROFILE`"),
    late: Pass("which functions a pass lowers again: they are kept as lowered last"),
    cycle_facts: Pass("read when the counted types are closed"),
    report_sites: Pass("read for a report (`VELT_CYCLE_SITES`), an option"),
    proxy_loaded: Asked("proxy_loaded"),
    deferred: Pass("versions of a function made with it: named as works"),
    deferred_new: Pass("versions of a function made with it: named as works"),
    versioned: Pass("a count for `VELT_LOWER_PROFILE`"),
    types: Pass("types by number: named (keep/names.rs)"),
    aggs: Pass("layouts by number: named (keep/names.rs)"),
    externs: Pass("declared again from a version's own (`KeptVersion::externs`)"),
    extern_map: Pass("declared again from a version's own (`KeptVersion::externs`)"),
    c_shapes: Pass("of a C call's extern, which goes by its declaration"),
    cur_tuple_writes: Pass("of the function being built"),
    cur_read_params: Pass("of the function being built"),
    statics: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    module_desc: Told("module"),
    reassigned_slots: Asked("slot_reassigned"),
    assigned_fields: Asked("field_assigned"),
    key_orders: Asked("key_order per_object literal_order"),
    fn_writes: Asked("writes variable_writes hook_writes variable_hook_writes called_fn"),
    prelude_error: Asked("prelude_error"),
    prelude_type_error: Asked("type_error_def"),
    tla_mark: Asked("tla_mark"),
    static_map: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    undefined_unions: Asked("undefined_union"),
    tables: Asked("table_data"),
    static_atomics: Asked("static_atomic"),
    slot_index: Asked("slot"),
    fut_header: Pass("a layout, named by what it holds (keep/names.rs)"),
    sched_tasks: Told("sched"),
    sched_used: Told("sched"),
    isolates: Pass("who reads it asks `module_sched` first, and is not kept; `note_isolates` is of a function taken too"),
    app_fn_values: Told("app_fn_value"),
    isolate_mark: Pass("the definition `note_isolates` compares with"),
    sched_observers: Told("sched"),
    sched_steps: Told("sched"),
    module_hooks_declared: Asked("module_hook"),
    hook_externs: Asked("hook"),
    held: Pass("the work left"),
    statics_table: Pass("of `velt_main` and the release of the statics, which are not kept"),
    cycle_descs: Told("cycle_desc"),
    cycle_table: Pass("filled in from `cycle_descs`"),
    value_ids: Asked("class_id_word"),
    funcs: Pass("the functions: what one reads of another is a question or keeps it from being kept"),
    work_map: Pass("the functions: what one reads of another is a question or keeps it from being kept"),
    queue: Pass("the work left"),
    iface_glues: Pass("the work left"),
    fn_tables: Pass("the work left"),
    unique_params: Told("unique_param"),
    declared_unique: Pass("of the function being built, bound as `unique_params`"),
    building: Pass("the work left"),
    built_log: Pass("the work done, for `velt dev`"),
    asyncs: Asked("frame"),
    by_ref_params: Asked("by_ref_param"),
    lay: Each("layouts and tables by type: questions of their own (`layout`, `class_key`, `subclass_text` ...) or named"),
    glue_slots: Told("dispatches class_glue"),
    locs: Option,
    debug: Asked("debug_info"),
    debug_std: Asked("debug_std"),
    untracked: Asked("tracks_caller"),
    tracked_size: Asked("tracks_by_arg"),
    quiet: Asked("quiet"),
    started_returns: Asked("returns_lazy"),
    field_writes: Asked("field_written field_rewritten loose_may_write drops_dispose stores"),
    value_params: Asked("value_params"),
    dispose_types: Asked("drops_dispose"),
    known_calls: Asked("held_fn"),
    callee_stores: Asked("stores"),
    plain_returns: Asked("returns_plain"),
    literal_returns: Asked("returns_literals"),
    callees: Pass("the numbers of `callee_ids`, named by what is called"),
    callee_ids: Pass("the numbers of `callee_ids`, named by what is called"),
    str_objects: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    shapes_made: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    str_box_words: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    symbol_records: Pass("statics by number: named (keep/statics.rs), or their function is not kept"),
    boxing: Each("every set is behind a type whose reads are questions (ask.rs)"),
    numbered: Asked("number"),
    facts: Each("every set is behind a type whose writes are told (tell.rs, boxing/told.rs)"),
    dyn_call_lookup: Pass("an argument of `generic_slot`"),
    shapes: Pass("shared bodies: neither they nor what calls one is kept"),
    iface_impls: Asked("impls_of"),
    ext_memo: Asked("ext_impl"),
    exists_memo: Asked("bound_holds"),
    own_clones: Asked("own_clone inherits_clone"),
    honoured_clones: Asked("own_clone"),
    program_disposes: Asked("drop_may_dispose"),
    new_tags: Asked("new_tags"),
    reaches_dispose_memo: Asked("drop_may_dispose"),
    reaches_fn_memo: Asked("reaches_fn"),
    reenters_memo: Asked("walk_reenters"),
    fn_replaceable_memo: Asked("fn_replaceable"),
    dyn_modes_memo: Asked("dyn_modes"),
    mutex_memo: Asked("holds_mutex"),
    anon: Asked("canon"),
    can_throw: Asked("value_throws instance_throws body_throws closure_type counted_throwing finally_may_throw slot_can_throw"),
    answered_shapes: Asked("canon"),
    instances_throw: Asked("instance_throws"),
    rejecting: Asked("has_rejecting rejects_any"),
    names: Pass("names of what has a number"),
    spellings: Asked("spelling"),
    generated_canon: Asked("generated_code"),
    cur_def: Pass("of the function being built"),
    cur_mode: Pass("of the function being built"),
    cur_own: Pass("of the function being built"),
    cur_own_deep: Pass("of the function being built"),
    by_mode_target: Pass("of the function being built"),
    closure_parents: Asked("closure_parent"),
    nothing_clashes: Refused,
    too_large: Refused,
    atomic_copies: Refused,
    user_site: Pass("where an error is shown: a function with one is not kept"),
    fn_sites: Pass("where an error is shown: a function with one is not kept"),
    inst: Refused,
    share_sites: Pass("where an error is shown, which a build without the store looks for again"),
    shared_locks: Pass("found when the counted types are closed, from facts told"),
    share_from: Pass("found when the counted types are closed, from facts told"),
    map_fields: Pass("of the type being laid out"),
    missed: Pass("a function that throws unfound is lowered again in another pass: no version is of one"),
    counted_missed: Pass("the answers of can_throw go by it"),
    held_types: Pass("who reads it is lowered in every build (`record::own`)"),
    impl_indexes: Pass("who reads it is lowered in every build (`record::own`)"),
    asks_mode: Asked("fn_asks_mode"),
    captured_types: Asked("clone_rings"),
    finds_keys_in_tables: Option,
    key_tables: Pass("tables by what is in them: kept code brings its own"),
    text_tables: Pass("tables by what is in them: kept code brings its own"),
    watch_descs: Pass("tables by what is in them: kept code brings its own, and tells what they call"),
    lazy_hands: Asked("lazy_hands"),
    lazy_tuples: Asked("lazy_tuple"),
    readers: Pass("of a lowering `velt dev` keeps, which takes no function"),
    unwinding: Asked("unwind_pads"),
}

/// The questions, facts and counts the lines name are there.
#[test]
fn the_fields_are_asked_or_told_as_they_say() {
    let again = include_str!("again.rs");
    let take = include_str!("take.rs");
    let program = include_str!("../program.rs");
    let errors = program.split("fn errors_found").nth(1).unwrap();
    let errors = errors.split("\n    }").next().unwrap();
    for (field, by) in FIELDS {
        let missing: Vec<&str> = match by {
            Asked(questions) => (questions.split(' '))
                .filter(|q| {
                    let line = [format!(" {q}: |"), format!("\"{q}\"")];
                    !line.iter().any(|l| again.contains(l)) && !UNANSWERED.contains(q)
                })
                .collect(),
            Told(facts) => (facts.split(' '))
                .filter(|f| !take.contains(&format!("\"{f}\"")))
                .collect(),
            Refused if errors.contains(&format!("self.{field}.")) => vec![],
            Refused => vec!["a count of errors"],
            Each(why) | Pass(why) if why.is_empty() => vec!["a reason"],
            Each(_) | Pass(_) | Option => vec![],
        };
        assert!(missing.is_empty(), "`{field}`: no {missing:?}");
    }
}

/// The questions whose answer may change within a pass are those noted with the answer each
/// function got (`record::asked_now`); any other has one for the whole pass.
#[test]
fn what_changes_within_a_pass_is_noted_for_each() {
    fn asked(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() {
                asked(&e, out);
            } else if e.extension().is_some_and(|x| x == "rs") && !e.ends_with("cx_fields_tests.rs")
            {
                let text = std::fs::read_to_string(&e).unwrap();
                let names = text.split("asked_now(\"").skip(1);
                out.extend(names.map(|n| n.split('"').next().unwrap().to_string()));
            }
        }
    }
    let mut found = vec![];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lower");
    asked(&dir, &mut found);
    found.sort();
    found.dedup();
    assert_eq!(found, super::again::CHANGING);
}
