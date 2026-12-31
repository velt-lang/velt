//! Counted work of the parts of a check that once grew faster than the program: the
//! breadth-first type searches (`type_reach`, #859), the functions that make literals the
//! interfaces an `any` is cast to (`literal_ifaces_via_any`), the checks of arrow functions
//! (`body::expr::closure`, #859), of expressions (`FnCx::expr`, spread operands checked again
//! per operator), the resolution of exports (`collect::exports`, barrels walked again per
//! imported name), the check of stores by key (`ownership::local_async::keyed`) and the walk of a
//! module's scopes for its decorators (`decorators::scope`) and the walks of a function's body for
//! the closures it holds in a `const` (`ownership::local_closures`), the states the move check
//! carries through loops (`moves`), the bodies of type aliases (`alias_expand`) and the matches of patterns (`infer`). The scaling
//! tests compare these counts
//! between program sizes, which unlike CPU time doesn't depend on the load of the machine (#1502).

use std::sync::atomic::{AtomicU64, Ordering};

// Counted with a plain load and store, not an atomic add: the expression count is taken once per
// expression checked, where a locked add would cost more than the rest of the bookkeeping. Checks
// running at the same time may lose counts; the scaling tests run one check at a time. The move
// check runs a program's functions at the same time (par.rs), so its two counts add atomically
// (`add_shared`): they are few, once per pass over a loop or branch.
static TYPE_SEARCH: AtomicU64 = AtomicU64::new(0);
static CLOSURE_CHECKS: AtomicU64 = AtomicU64::new(0);
static EXPR_CHECKS: AtomicU64 = AtomicU64::new(0);
static LITERAL_SLOTS: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static EXPORTS: AtomicU64 = AtomicU64::new(0);
static MISSED_CATCH_STEPS: AtomicU64 = AtomicU64::new(0);
static EARLY_ACCESSORS: AtomicU64 = AtomicU64::new(0);
static KEYED: AtomicU64 = AtomicU64::new(0);
static MEMO_TRIALS: AtomicU64 = AtomicU64::new(0);
static DECORATOR_SCOPE_STEPS: AtomicU64 = AtomicU64::new(0);
static LOCAL_CLOSURE_STEPS: AtomicU64 = AtomicU64::new(0);
static MOVE_LOOP_STATE: AtomicU64 = AtomicU64::new(0);
static ALIAS_BODIES: AtomicU64 = AtomicU64::new(0);
static MOVE_PASSES: AtomicU64 = AtomicU64::new(0);
static MOVE_BRANCH_STATE: AtomicU64 = AtomicU64::new(0);
static TRIAL_LOCALS: AtomicU64 = AtomicU64::new(0);
static PART_IMPL_STEPS: AtomicU64 = AtomicU64::new(0);
static MATCH_STEPS: AtomicU64 = AtomicU64::new(0);
static GUARD_FLOW_STEPS: AtomicU64 = AtomicU64::new(0);
static HELD_TYPES: AtomicU64 = AtomicU64::new(0);
static REPLACING_VISITS: AtomicU64 = AtomicU64::new(0);
static RECORD_ORDER_STEPS: AtomicU64 = AtomicU64::new(0);
static BOXED_TYPES: AtomicU64 = AtomicU64::new(0);
static SOURCE_LISTS: AtomicU64 = AtomicU64::new(0);
static VIEW_PAIRS: AtomicU64 = AtomicU64::new(0);
static GENERIC_CAST_WALKS: AtomicU64 = AtomicU64::new(0);
static VIEW_LOOKS: AtomicU64 = AtomicU64::new(0);
static LOOK_HELD_WALKS: AtomicU64 = AtomicU64::new(0);
static TAG_WALKS: AtomicU64 = AtomicU64::new(0);
static ELEMENT_FLOW_STEPS: AtomicU64 = AtomicU64::new(0);
static TYPE_SPELLING: AtomicU64 = AtomicU64::new(0);
static RELATED: AtomicU64 = AtomicU64::new(0);
static VIEW_COPY_STEPS: AtomicU64 = AtomicU64::new(0);
static SLOT_PAIRS: AtomicU64 = AtomicU64::new(0);
static ALIKE_TYPES: AtomicU64 = AtomicU64::new(0);
static CLASS_STEPS: AtomicU64 = AtomicU64::new(0);
static BODY_SCANS: AtomicU64 = AtomicU64::new(0);
static FROZEN_PAIRS: AtomicU64 = AtomicU64::new(0);
static ALIKE_PAIRS: AtomicU64 = AtomicU64::new(0);
static GROUP_BUILDS: AtomicU64 = AtomicU64::new(0);
static CHANGE_WALKS: AtomicU64 = AtomicU64::new(0);
static REPLY_WORDS: AtomicU64 = AtomicU64::new(0);
static HELD_PARTS: AtomicU64 = AtomicU64::new(0);
static PRINTED_STEPS: AtomicU64 = AtomicU64::new(0);
static LOCK_STEPS: AtomicU64 = AtomicU64::new(0);
static FLOW_BODIES: AtomicU64 = AtomicU64::new(0);
static RERUN_BODIES: AtomicU64 = AtomicU64::new(0);
static CROSSING_CHECKS: AtomicU64 = AtomicU64::new(0);
static CAPTURE_SETUPS: AtomicU64 = AtomicU64::new(0);
static WRITTEN_DEFS: AtomicU64 = AtomicU64::new(0);
static WRITTEN_RECORDS: AtomicU64 = AtomicU64::new(0);
static IMPLS_WALKED: AtomicU64 = AtomicU64::new(0);

/// Adds `n` to `counter`.
fn add(counter: &AtomicU64, n: u64) {
    counter.store(counter.load(Ordering::Relaxed) + n, Ordering::Relaxed);
}

/// As [`add`], for work that threads of one check do at the same time: none is lost.
fn add_shared(counter: &AtomicU64, n: u64) {
    counter.fetch_add(n, Ordering::Relaxed);
}

/// Adds `n` types looked at to find the object types that are one once lowered (`extra_keys`).
pub(crate) fn add_alike_types(n: u64) {
    add(&ALIKE_TYPES, n);
}

/// A body was read for the conversions and instantiations it holds (`any_iface_sites::scan`).
pub(crate) fn add_body_scan() {
    add(&BODY_SCANS, 1);
}

/// A freezable type was compared with an object type (`freezable::with_related`).
pub(crate) fn add_frozen_pair() {
    add(&FROZEN_PAIRS, 1);
}

/// Two types were compared for a difference beside what the functions in them throw
/// (`object_copies::alike`), parts of larger ones included.
pub(crate) fn add_alike_pair() {
    add(&ALIKE_PAIRS, 1);
}

/// The dispatch groups of the whole program were built (`throws::groups`).
pub(crate) fn add_group_build() {
    add(&GROUP_BUILDS, 1);
}

/// A function was walked for what it changes of a parameter (`ownership::local_async::changes`).
pub(crate) fn add_change_walk() {
    add(&CHANGE_WALKS, 1);
}

/// 64 more replies of a type compared with another's (`ownership::local_async::replies`).
pub(crate) fn add_reply_word() {
    add(&REPLY_WORDS, 1);
}

/// `n` more types and implementations looked at to tell what a printed interface value may hold
/// (`body::lazy_std` `live_circular.rs`).
pub(crate) fn add_printed_steps(n: usize) {
    add(&PRINTED_STEPS, n as u64);
}

/// One more type looked into for what its values may hold.
pub(crate) fn add_held_part() {
    add(&HELD_PARTS, 1);
}

/// Adds `n` variables a store was followed to, functions looked at for a method's name, or types
/// asked what they hold, for what the program's functions do with their arguments
/// (`ownership::locked::summary`).
pub(crate) fn add_lock_steps(n: u64) {
    add(&LOCK_STEPS, n);
}

/// The closures that cross to other threads were checked for what they change, once more.
pub(crate) fn add_crossing_check() {
    add(&CROSSING_CHECKS, 1);
}

/// So many definitions, and records of them, were written after the modes.
pub(crate) fn add_written(defs: usize, records: usize) {
    add(&WRITTEN_DEFS, defs as u64);
    add(&WRITTEN_RECORDS, records as u64);
}

/// The function values and stores for a walk of changed captures were asked for.
pub(crate) fn add_capture_setup() {
    add(&CAPTURE_SETUPS, 1);
}

/// The flow of object values in one more body was worked out (`copy_flow`).
pub(crate) fn add_flow_body() {
    add(&FLOW_BODIES, 1);
}

/// One more body was read for what it runs, to tell whether a closure may be called again while it
/// runs (`ownership::exclusive::reentrant`).
pub(crate) fn add_rerun_body() {
    add(&RERUN_BODIES, 1);
}

/// Adds `n` types looked at by a type search.
pub(crate) fn add_type_search(n: u64) {
    add(&TYPE_SEARCH, n);
}

/// Counts one check of an arrow function's body (a trial against a member of a union of
/// function types, or the real one).
pub(crate) fn add_closure_check() {
    add(&CLOSURE_CHECKS, 1);
}

/// Counts one function looked at for the `catch` a warning names (`throws::any_missed`).
pub(crate) fn add_missed_catch_step() {
    add(&MISSED_CATCH_STEPS, 1);
}

/// Counts one accessor whose errors are worked out while views are looked for early
/// (`Ctx::accessor_fn_throws`).
pub(crate) fn add_early_accessor() {
    add(&EARLY_ACCESSORS, 1);
}

/// Counts one check of an expression (trials included).
pub(crate) fn add_expr_check() {
    add(&EXPR_CHECKS, 1);
}

/// Counts one function made for a literal held as `any` to be an interface
/// (`literal_ifaces_via_any`).
pub(crate) fn add_literal_slot() {
    add(&LITERAL_SLOTS, 1);
}

/// Adds `n` spreads and looks asked for one kind of literal that lost a field
/// (`object_copies::left_out`), or bodies walked and spreads asked for such literals
/// (`object_copies::literal_flow`, `derived`).
pub(crate) fn add_left_out(n: u64) {
    add(&LEFT_OUT, n);
}

/// Adds `n` module items or export names the resolution of exports looked at.
pub(crate) fn add_export_work(n: u64) {
    add(&EXPORTS, n);
}

/// Counts one remembered trial run (`body::expr::trial_memo`), not one answered from memory.
pub(crate) fn add_memo_trial() {
    add(&MEMO_TRIALS, 1);
}

/// Adds `n` steps of the check of stores by key, or of finding the functions a call through a
/// function value may run.
pub(crate) fn add_keyed_work(n: u64) {
    add(&KEYED, n);
}

/// Adds `n` definitions looked at to find the classes that extend one
/// (`ownership::local_async::types`).
pub(crate) fn add_class_steps(n: usize) {
    add(&CLASS_STEPS, n as u64);
}

/// Counts a part of a parameter's type compared with the argument's for a promise that never
/// settles (`FnCx::never_promise_slot`).
pub(crate) fn add_slot_pair() {
    add(&SLOT_PAIRS, 1);
}

/// Adds a type looked into for what its values hold (`crate::object_copies::holds_by`).
pub(crate) fn add_held_type() {
    add(&HELD_TYPES, 1);
}

pub(crate) fn add_record_order_steps(n: u64) {
    add(&RECORD_ORDER_STEPS, n);
}

/// A type was looked into, or carried to a caller, for the functions held as `any`.
pub(crate) fn add_boxed_type() {
    add(&BOXED_TYPES, 1);
}

/// A list of the types of the objects held as `any` was made.
pub(crate) fn add_source_list() {
    add(&SOURCE_LISTS, 1);
}

/// The program was walked for the types its generic code casts to (`Ctx::instantiated_view_targets`).
pub(crate) fn add_generic_cast_walk() {
    add(&GENERIC_CAST_WALKS, 1);
}

/// A look at the program's views (`Ctx::with_types_kept`).
pub(crate) fn add_view_look() {
    add(&VIEW_LOOKS, 1);
}

/// The program was walked in such a look for the types held as `any`.
pub(crate) fn add_look_held_walk() {
    add(&LOOK_HELD_WALKS, 1);
}

/// Adds `n` pairs of an object type and a type it may be a view at that were looked at
/// (`view_refusal`).
pub(crate) fn add_view_pairs(n: usize) {
    add(&VIEW_PAIRS, n as u64);
}

/// Every pair of types is looked at for views, not those the index gives alone, and both ways must
/// say the same: for the tests ([`compare_views`], or `VELT_VIEW_PAIRS=1` for a compiler run by one).
#[cfg(debug_assertions)]
pub(crate) fn views_compared() -> bool {
    COMPARE_VIEWS.load(Ordering::Relaxed)
        || std::env::var_os("VELT_VIEW_PAIRS").is_some_and(|v| v == "1")
}

#[cfg(debug_assertions)]
static COMPARE_VIEWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Checks from now on compare the views found by the index with those of every pair.
#[cfg(debug_assertions)]
pub fn compare_views() {
    COMPARE_VIEWS.store(true, Ordering::Relaxed);
}

/// A module was looked through for a `[Symbol.toStringTag]` (`Ctx::writes_string_tag`).
pub(crate) fn add_tag_walk() {
    add(&TAG_WALKS, 1);
}

/// Adds `n` steps of the walk of a module's scopes for its decorators, or of a lookup in them.
pub(crate) fn add_decorator_scope_steps(n: u64) {
    add(&DECORATOR_SCOPE_STEPS, n);
}

/// Adds `n` expressions the walks of a function's body for its `const`-held closures looked at
/// (`ownership::local_closures`).
pub(crate) fn add_local_closure_steps(n: u64) {
    add(&LOCAL_CLOSURE_STEPS, n);
}

/// Adds `n` entries of the move check's state that a pass over a loop started from (`moves`).
pub(crate) fn add_move_loop_state(n: u64) {
    add_shared(&MOVE_LOOP_STATE, n);
}

/// Counts one resolution of a type alias's body (`alias_expand`).
pub(crate) fn add_alias_body() {
    add(&ALIAS_BODIES, 1);
}

/// Counts a pass of the move check over a loop or a `finally` block (`moves`).
pub(crate) fn add_move_pass() {
    add(&MOVE_PASSES, 1);
}

/// Adds `n` entries of the move check's state copied for a branch (`moves`).
pub(crate) fn add_move_branch_state(n: u64) {
    add_shared(&MOVE_BRANCH_STATE, n);
}

/// Adds `n` locals of a function copied to undo a trial (`FnCx::trial_frames`).
pub(crate) fn add_trial_locals(n: u64) {
    add(&TRIAL_LOCALS, n);
}

/// Adds `n` implementations the lookup for an intersection's member looked at, or tried to make
/// (`part_access`).
pub(crate) fn add_part_impl_steps(n: u64) {
    add(&PART_IMPL_STEPS, n);
}

/// Counts one pair of types a pattern's match looked at (`infer`).
pub(crate) fn add_match_step() {
    add(&MATCH_STEPS, 1);
}

/// Adds `n` expressions, names or scopes looked at to find the type guards that a program's errors
/// ask for (`body::asked_guards`).
pub(crate) fn add_guard_flow_steps(n: u64) {
    add(&GUARD_FLOW_STEPS, n);
}

/// Adds `n` places and edges looked at to find where a value may get to (`element_flow`).
pub(crate) fn add_element_flow_steps(n: usize) {
    add(&ELEMENT_FLOW_STEPS, n as u64);
}

/// Adds `n` parts of types written in a canonical spelling (`canon_key`).
pub(crate) fn add_type_spelling(n: u64) {
    add(&TYPE_SPELLING, n);
}

/// The implementations of interfaces looked at for what a dropped value runs
/// (`replaced_holders::implicit`).
pub(crate) fn add_impls_walked(n: usize) {
    add(&IMPLS_WALKED, n as u64);
}

/// A function was looked at for what it may replace.
pub(crate) fn add_replacing_visits(n: usize) {
    add(&REPLACING_VISITS, n as u64);
}

/// Two types compared as object types (`object_copies::related`).
pub(crate) fn add_related() {
    add(&RELATED, 1);
}

/// The types `f` compared so, which finds the copies a view sees.
pub(crate) fn of_view_copies<T>(f: impl FnOnce() -> T) -> T {
    let start = RELATED.load(Ordering::Relaxed);
    let out = f();
    add(&VIEW_COPY_STEPS, RELATED.load(Ordering::Relaxed) - start);
    out
}

/// The work of these kinds done in this process so far (checks run at the same time may lose
/// counts). A deterministic cost measure, like [`crate::InstantiationWork`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckWork {
    /// Types the breadth-first searches of the type graph looked at, past the first one of each
    /// search (`owns_resource`, `uncopyable_part`, `holds_promise`).
    pub type_search: u64,
    /// Arrow functions checked, trials included.
    pub closure_checks: u64,
    /// Functions looked at for the `catch` that misses errors of calls through `any`
    /// (`throws::any_missed`).
    pub missed_catch_steps: u64,
    /// Accessors whose errors were worked out while views were looked for early
    /// (`view_refusal/early.rs`).
    pub early_accessors: u64,
    /// Expressions checked, trials included.
    pub expr_checks: u64,
    /// Functions made for literals held as `any` to be the interfaces cast to
    /// (`literal_ifaces_via_any`).
    pub literal_slots: u64,
    /// Spreads and looks asked for the literals that lost a field of a spread
    /// (`object_copies::left_out`).
    pub left_out: u64,
    /// Module items and export names the resolution of exports looked at (`export *` chains,
    /// export lists, export tables).
    pub exports: u64,
    /// Summary entries applied, key sets combined and fields looked at by the check of stores by
    /// key, and function values tried against the type of a call through a function value.
    pub keyed: u64,
    /// Parts of parameters' types compared with their arguments' for a promise that never settles
    /// (`FnCx::never_promise_slot`).
    pub slot_pairs: u64,
    /// Types looked into for what their values hold (`object_copies::holds_by`).
    pub held_types: u64,
    /// Pairs of types compared as object types (`object_copies::related`).
    pub related: u64,
    /// Functions looked at for whether a right-hand side may replace the object its target lies in
    /// (`replaced_holders`).
    pub replacing_visits: u64,
    /// Writes, uses and sources of records looked at to find what a cast of one misses
    /// (`record_cast_views::order`).
    pub record_order_steps: u64,
    pub impls_walked: u64,
    /// Types looked into, or carried to a caller of a generic body, for the functions held as `any`
    /// (`fn_hiding::boxed`).
    pub boxed_types: u64,
    /// Lists made of the types of the objects held as `any`, each of which may walk the program
    /// (`view_classes`).
    pub source_lists: u64,
    /// Pairs of an object type and a type it may be a view at that were looked at
    /// (`view_refusal`).
    pub view_pairs: u64,
    /// Walks over the program for the types its generic code casts to
    /// (`Ctx::instantiated_view_targets`).
    pub generic_cast_walks: u64,
    /// Looks at the program's views (`Ctx::with_types_kept`).
    pub view_looks: u64,
    /// Walks over the program for the types held as `any`, made in those looks.
    pub look_held_walks: u64,
    /// Modules looked through for a `[Symbol.toStringTag]` (`Ctx::writes_string_tag`).
    pub tag_walks: u64,
    /// Remembered trials run, not counting those answered from memory (`trial_memo`).
    pub memo_trials: u64,
    /// Nodes the walk of a module's scopes for its decorators looked at, and regions its lookups
    /// looked at.
    pub decorator_scope_steps: u64,
    /// Expressions the walks of a function's body for the closures it holds in a `const` looked
    /// at (`ownership::local_closures`).
    pub local_closure_steps: u64,
    /// Entries of the move check's state that its passes over loops started from (`moves`).
    pub move_loop_state: u64,
    /// Bodies of type aliases resolved, once more for each other use (`alias_expand`).
    pub alias_bodies: u64,
    /// Passes of the move check over loops and `finally` blocks (`moves`).
    pub move_passes: u64,
    /// Entries of the move check's state copied for the branches of an `if` or a `match`.
    pub move_branch_state: u64,
    /// Locals of a function copied to undo a trial (`FnCx::trial_frames`).
    pub trial_locals: u64,
    /// Implementations looked at, or tried to make, for the accesses of an intersection's member
    /// at each instantiation (`part_access`).
    pub part_impl_steps: u64,
    /// Pairs of types the matches of generic patterns looked at (`infer`).
    pub match_steps: u64,
    /// Expressions, names and scopes looked at to find the type guards that the errors of a check
    /// ask for (`body::asked_guards`).
    pub guard_flow_steps: u64,
    /// Places and edges looked at to find which writes reach an element or an object held as a
    /// dynamic value (`element_flow`).
    pub element_flow_steps: u64,
    /// Parts of types written in the spellings that unions order their members by (`canon_key`).
    pub type_spelling: u64,
    /// Types compared to find the copies a view sees (`object_copies::view_spreads`).
    pub view_copy_steps: u64,
    pub alike_types: u64,
    /// Definitions looked at to find the classes that extend one
    /// (`ownership::local_async::types`).
    pub class_steps: u64,
    /// Bodies read for the conversions and instantiations they hold (`any_iface_sites`).
    pub body_scans: u64,
    /// Freezable types compared with the object types of the program (`freezable`).
    pub frozen_pairs: u64,
    /// Types, and parts of them, compared beside what the functions in them throw
    /// (`object_copies::alike`).
    pub alike_pairs: u64,
    /// How often the dispatch groups of the whole program were built (`throws::groups`).
    pub group_builds: u64,
    /// Functions walked for what they change of a parameter (`ownership::local_async::changes`).
    pub change_walks: u64,
    /// Replies of a type compared with another's, 64 at a time (`ownership::local_async::replies`).
    pub reply_words: u64,
    /// Types looked into for what a value of a type may hold (`ownership::local_async::held_types`).
    pub held_parts: u64,
    /// Types and implementations looked at to tell what printed interface values may hold.
    pub printed_steps: u64,
    /// Variables a store was followed to, functions looked at for a method's name and types asked
    /// what they hold, for what the functions do with their arguments
    /// (`ownership::locked::summary`).
    pub lock_steps: u64,
    /// Bodies whose flow of object values was worked out, as a copy got there (`copy_flow`).
    pub flow_bodies: u64,
    /// Bodies read for what they run, to tell whether a closure may be called again while it runs
    /// (`ownership::exclusive::reentrant`).
    pub rerun_bodies: u64,
    /// Rounds in which the closures that cross to other threads were checked for what they change
    /// (`ownership::check_crossing_changes`).
    pub crossing_checks: u64,
    /// Times recording changed captures asked for function values and stores.
    pub capture_setups: u64,
    /// Definitions, and their records, that the passes after the modes wrote in a kept check's reload
    /// (`kept_checks`).
    pub written_defs: u64,
    pub written_records: u64,
}

/// See [`CheckWork`].
pub fn check_work() -> CheckWork {
    CheckWork {
        type_search: TYPE_SEARCH.load(Ordering::Relaxed),
        closure_checks: CLOSURE_CHECKS.load(Ordering::Relaxed),
        missed_catch_steps: MISSED_CATCH_STEPS.load(Ordering::Relaxed),
        early_accessors: EARLY_ACCESSORS.load(Ordering::Relaxed),
        expr_checks: EXPR_CHECKS.load(Ordering::Relaxed),
        literal_slots: LITERAL_SLOTS.load(Ordering::Relaxed),
        left_out: LEFT_OUT.load(Ordering::Relaxed),
        exports: EXPORTS.load(Ordering::Relaxed),
        keyed: KEYED.load(Ordering::Relaxed),
        held_types: HELD_TYPES.load(Ordering::Relaxed),
        related: RELATED.load(Ordering::Relaxed),
        replacing_visits: REPLACING_VISITS.load(Ordering::Relaxed),
        record_order_steps: RECORD_ORDER_STEPS.load(Ordering::Relaxed),
        impls_walked: IMPLS_WALKED.load(Ordering::Relaxed),
        boxed_types: BOXED_TYPES.load(Ordering::Relaxed),
        source_lists: SOURCE_LISTS.load(Ordering::Relaxed),
        view_pairs: VIEW_PAIRS.load(Ordering::Relaxed),
        generic_cast_walks: GENERIC_CAST_WALKS.load(Ordering::Relaxed),
        view_looks: VIEW_LOOKS.load(Ordering::Relaxed),
        look_held_walks: LOOK_HELD_WALKS.load(Ordering::Relaxed),
        tag_walks: TAG_WALKS.load(Ordering::Relaxed),
        memo_trials: MEMO_TRIALS.load(Ordering::Relaxed),
        decorator_scope_steps: DECORATOR_SCOPE_STEPS.load(Ordering::Relaxed),
        local_closure_steps: LOCAL_CLOSURE_STEPS.load(Ordering::Relaxed),
        move_loop_state: MOVE_LOOP_STATE.load(Ordering::Relaxed),
        alias_bodies: ALIAS_BODIES.load(Ordering::Relaxed),
        move_passes: MOVE_PASSES.load(Ordering::Relaxed),
        move_branch_state: MOVE_BRANCH_STATE.load(Ordering::Relaxed),
        trial_locals: TRIAL_LOCALS.load(Ordering::Relaxed),
        part_impl_steps: PART_IMPL_STEPS.load(Ordering::Relaxed),
        match_steps: MATCH_STEPS.load(Ordering::Relaxed),
        guard_flow_steps: GUARD_FLOW_STEPS.load(Ordering::Relaxed),
        element_flow_steps: ELEMENT_FLOW_STEPS.load(Ordering::Relaxed),
        type_spelling: TYPE_SPELLING.load(Ordering::Relaxed),
        view_copy_steps: VIEW_COPY_STEPS.load(Ordering::Relaxed),
        slot_pairs: SLOT_PAIRS.load(Ordering::Relaxed),
        alike_types: ALIKE_TYPES.load(Ordering::Relaxed),
        class_steps: CLASS_STEPS.load(Ordering::Relaxed),
        body_scans: BODY_SCANS.load(Ordering::Relaxed),
        frozen_pairs: FROZEN_PAIRS.load(Ordering::Relaxed),
        alike_pairs: ALIKE_PAIRS.load(Ordering::Relaxed),
        group_builds: GROUP_BUILDS.load(Ordering::Relaxed),
        change_walks: CHANGE_WALKS.load(Ordering::Relaxed),
        reply_words: REPLY_WORDS.load(Ordering::Relaxed),
        held_parts: HELD_PARTS.load(Ordering::Relaxed),
        printed_steps: PRINTED_STEPS.load(Ordering::Relaxed),
        lock_steps: LOCK_STEPS.load(Ordering::Relaxed),
        flow_bodies: FLOW_BODIES.load(Ordering::Relaxed),
        rerun_bodies: RERUN_BODIES.load(Ordering::Relaxed),
        crossing_checks: CROSSING_CHECKS.load(Ordering::Relaxed),
        capture_setups: CAPTURE_SETUPS.load(Ordering::Relaxed),
        written_defs: WRITTEN_DEFS.load(Ordering::Relaxed),
        written_records: WRITTEN_RECORDS.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    /// The threads of one move check lose no counts: a scaling test that compares two of them
    /// failed by chance when they did.
    #[test]
    fn threads_counting_at_once_lose_nothing() {
        const EACH: u64 = 100_000;
        let start = super::check_work();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..EACH {
                        super::add_move_loop_state(1);
                        super::add_move_branch_state(1);
                    }
                });
            }
        });
        // Other tests of this process may count too.
        let end = super::check_work();
        assert!(end.move_loop_state - start.move_loop_state >= 4 * EACH);
        assert!(end.move_branch_state - start.move_branch_state >= 4 * EACH);
    }
}
