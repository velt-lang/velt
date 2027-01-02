//! Semantic analysis: name resolution, type checking/inference, ownership analysis → [`hir::Program`].
//! `hir.rs` and the `check` signature are contracts (maintainer-owned).
//!
//! Pipeline inside `check` (after [`generic_arrows`] rewrites module-level generic arrows):
//! 1. [`collect`]: a definition per module-level item of every module (prelude modules'
//!    exports are visible everywhere), type shapes, signatures, vtables, interface impls.
//! 2. [`body`]: module constants, defaults, then every function body: resolve names, type-check
//!    bidirectionally (with type-argument inference) and desugar into HIR, closures as functions
//!    of their own. [`instantiation_cycles`] then rejects generic recursion whose types grow.
//! 3. [`ownership`]: infer which params / receivers / bindings take ownership (fixpoint), patch
//!    call sites, make string moves soft (strings are values); reject moves out of borrowed places.
//! 4. [`throws`]: infer each function's thrown type (fixpoint over the call graph); then
//!    [`record_keys`] and [`json`] (what JSON glue is generated for).
//! 5. [`moves`]: flow-sensitive use-after-move / use-before-init analysis; soft moves (async-call
//!    arguments, strings) used again become clones (`ownership::clone_reused`); then exclusive
//!    access (`check_exclusive`), thread boundaries, and what gets past a lock (`check_locked`).
//! 6. `main` validation, [`finalize`] into a `hir::Program`.
//!
//! [`ide::check_for_ide`] runs steps 1–5 with side tables recorded for editors instead.

#[cfg(test)] // by its name, for the integration tests' loader (`script_locals_tests.rs`)
extern crate self as velt_sema;
pub mod console_format;
pub mod hir;
pub mod js_protos;
pub mod lazy_bodies;

mod absent_fields;
mod added_define_fns;
mod analysis;
mod call_copies;
mod ctx_lookup;
mod lib_dom_names;
mod literal_ifaces_via_any;
mod named_calls;
mod not_found_notes;
pub mod range_literals;
mod reserved;
pub(crate) use reserved::{reserved_key, reserved_key_message, reserved_prefixes};
mod alias_expand;
mod alike_orders;
mod anon;
mod anon_unions;
mod any;
mod any_defaults;
mod any_held;
mod any_iface_sites;
mod array_rest;
mod asserted_targets;
mod assigned_fields;
mod ast_walk;
mod ast_walk_mut;
mod atomic_copies;
mod augment_scope;
pub mod back_links;
mod body;
mod bound_fields;
mod brands;
mod c_memory;
mod call_sigs;
mod callables;
mod check_work;
mod class_views;
mod closed_types;
mod closure_names;
pub mod closure_sites;
pub mod closure_uses;
mod collect;
mod contained_closures;
mod copy_flow;
mod copy_types;
mod creation_notes;
mod ctor_reads;
mod ctx;
mod decorators;
mod def_digest;
mod defined_accessors;
mod defined_props;
mod defs;
mod delegate_close;
mod deleted_props;
mod discriminants;
mod dispatch;
mod display;
pub mod effects;
mod element_flow;
mod enum_keys;
mod error_arguments;
mod error_message;
mod error_params;
pub mod expansive_types;
mod extra_keys;
mod facts;
mod ffi_ptr;
mod field_inference;
mod field_literals;
mod finalize;
mod fits_made;
mod flow;
mod fn_hiding;
mod fn_types;
pub mod for_head;
mod freezable;
mod fresh_returns;
mod frozen_generics;
mod frozen_reach;
pub mod generated;
mod generating;
mod generic_arrows;
mod generic_fns;
mod generic_override_sites;
mod generic_spread;
mod global_this;
mod gpu;
mod hand_back;
#[cfg(test)]
mod hasher_tests;
mod holds_promise;
mod hook_calls;
mod hooks;
pub mod key_order;
mod key_order_seen;
mod key_order_shapes;
mod key_order_writes;
mod lock_copies;
mod module_names;
mod never_made;
mod rejecters;
mod shared_shapes;
mod shown_accessors;
mod spawned_errors;
mod static_tables;
pub mod transfer_starts;
mod unshared_locks;
pub mod value_params;
mod values_thrown;
#[doc(hidden)]
pub use hook_calls::hook_args;
pub use hooks::NAMES as HOOK_NAMES;
mod called_params;
mod canon_key;
mod detached_methods;
pub mod entries;
mod glue_reach;
pub mod ide;
mod iface_inherited;
mod iface_method_checks;
mod iface_method_values;
mod iface_method_writes;
mod iface_names;
mod iface_overloads;
mod iface_writes;
mod impl_fns;
mod index_signatures;
mod infer;
mod infer_rest;
mod init_this;
mod inst_sites;
mod instantiation_cycles;
pub mod interface;
mod interface_merge;
mod intersection_class_parts;
mod intersection_members;
mod intersection_records;
mod intersections;
mod intrinsic_decls;
mod js_api;
mod json;
mod kept;
mod kept_again;
mod kept_alike;
mod kept_answers;
mod kept_block;
mod kept_c;
mod kept_calls;
mod kept_checks;
mod kept_const_reads;
mod kept_consts;
mod kept_copies;
mod kept_facts;
mod kept_imports;
mod kept_literals;
mod kept_more;
mod kept_numbers;
mod kept_orders;
mod kept_owned;
mod kept_plain;
mod kept_probe;
mod kept_reload;
mod kept_rules;
mod kept_scans;
mod kept_self_consts;
mod kept_shape;
mod kept_unchanged;
mod kept_unfree;
mod kept_versions;
mod kept_views;
mod kept_within;
mod key_groups;
mod known;
mod known_classes;
mod known_locks;
mod known_weak;
mod layout_merge;
mod linked;
mod literals;
mod main_fn;
mod module_chunks;
mod module_destructure;
mod module_scripts;
mod module_state;
mod moved_copies;
mod moves;
mod names_cause;
mod names_errors;
mod namespaces;
mod nested_closures;
mod object_assigns;
mod object_call_on;
mod object_copies;
mod object_ifaces;
mod object_view_demand;
mod object_views;
mod object_widen;
mod options;
mod overload_adapter;
mod overload_erasure;
mod overloads;
mod own_names;
mod ownership;
mod par;
mod param_copies;
mod part_access;
mod program;
mod promise_copies;
pub mod property_order;
mod read_first;
mod readonly;
mod record_cast_views;
mod record_interfaces;
mod record_keys;
pub mod record_traps;
mod recursive_aliases;
mod recursive_unions;
mod replaced_holders;
mod resolve;
mod resolve_typed_arrays;
mod rest_tuples;
mod rounds;
mod script_locals;
mod script_tdz;
mod settled_errors;
mod solved_matches;
mod source_answers;
mod source_facts;
mod source_module;
mod source_rewrites;
mod source_scans;
pub mod spread_sources;
pub mod std_known;
mod std_load;
mod struct_tuples;
mod suggest;
mod symbols;
mod synth_ifaces;
mod taken_names;
mod thread_locals;
mod throws;
mod timings;
mod to_rewrite;
mod ts_protocol;
mod tuple_rest;
mod type_defaults;
mod type_level;
mod type_meanings;
mod type_queries;
mod type_reach;
mod type_walk;
mod typeof_generic;
mod types;
mod undefined_args;
mod undefined_tests;
mod union_layouts;
mod union_views;
mod unions;
mod unique_symbols;
mod units;
mod utility_partial;
mod utility_types;
mod variadic_tuples;
mod view_classes;
mod view_generic_casts;
mod view_refusal;
mod visit;
mod visit_ref;
mod weak_threads;
mod weak_types;
mod whole_check;
mod written_types;

pub use body::expr::kept_lists::{lists_kept, KEPT_LIST};
pub use body::lazy_std::{ANY_BIGINT, ANY_COLLECTIONS, FN_METHODS, OWN_TO_JSON};
use velt_common::{Diagnostic, Diagnostics, Span};

/// The names of Node's globals `globalThis.<name>` reads (for tests).
#[doc(hidden)]
pub fn node_global_names() -> impl Iterator<Item = &'static str> {
    body::expr::NODE_GLOBALS.iter().map(|(n, _)| *n)
}
pub use body::expr::made_up::program_is_made_up;
pub use body::expr::regex_overrides::regex_tables::{regex_noted, REGEX_TEXT};
#[cfg(debug_assertions)]
pub use check_work::compare_views;
pub use check_work::{check_work, CheckWork};
pub use closure_names::{ClosureNames, LeftClosure};
pub use collect::OVERRIDDEN_ACROSS_STD;
pub use def_digest::{sets_of_defs, Digest, Digests, Files, Own};
pub use dispatch::{instantiation_work, InstantiationWork};
pub use error_message::may_have_getters as may_have_error_message_getters;
pub use generating::{check_generating, check_generating_kept, Checked};
pub use kept::{KeptCheck, PendingKept, Refused};
pub use kept_answers::Took;
pub use kept_imports::IMPORTS;
pub use kept_literals::{LiteralEdit, Reloaded};
pub use kept_more::{GONE, MORE};
pub use kept_numbers::Aligned;
pub use kept_owned::Late;
pub use kept_reload::{body_name, member_name};
pub use kept_rules::Waiting;
pub use module_names::ModuleNames;
pub use module_state::locked_access_work;
pub use options::CheckOptions;
pub use resolve::is_built_in_generic;
pub(crate) use rounds::FN_SITE_ROUNDS;
pub use source_module::{Imports, SourceModule, WorkerClass};
pub use std_load::{EntryFn, LoadFn, Loads, PrebuiltFn, SameFn, StdBatch, StdLoads};
pub use throws::closure_site_defs;
pub use timings::{check_rounds, executor_reached, forget_std_bodies_left};
pub use timings::{std_bodies, std_bodies_left};
pub use type_walk::Walked;
pub use types::is_built_in_type_name;
pub use units::at::{units_auto, units_on_disk, units_say, units_shipped};
pub use units::at::{
    units_packages_asked, units_with_packages, Again as UnitPackagesAgain, Fit as PackagesFit,
    UnitPackages,
};
pub use units::codec::content::{Aside, Contents, Near};
pub use units::made::{
    have_packages_unit, have_unit, make_only_with_packages, makes_another, makes_only_packages,
    refused_packages, take_missed as take_missed_unit, take_missed_packages, MissedUnit,
    ProgramsMiss, Refused as RefusedPackages,
};
pub use units::over::units_over_wanted;
pub use units::{
    late_error_planted, left_out_read, refuse_stubs, set_program_load, take_late_errors,
    take_stubs_refused, units_kept_any, units_std_modules,
};
pub use visit::{init_this_of, is_init_method, rebase_detached_locals};

pub use error_arguments::one_a_package as error_arguments_by_package;
pub(crate) use whole_check::{check_on_current_thread, check_timed};

mod sema_stack;
pub use sema_stack::SEMA_STACK_BYTES;
pub(crate) use sema_stack::{stack_address, FALLBACK_STACK_BUDGET, SEMA_STACK_BUDGET};

/// CONTRACT: check a whole program. `modules[root]` must define `main`.
/// Returns `Some(program)` iff there are no errors; warnings may accompany either outcome.
pub fn check(modules: &[SourceModule], root: usize) -> (Option<hir::Program>, Diagnostics) {
    check_with(modules, root, CheckOptions::default())
}

/// [`check`] with options (`velt check` checks library modules, which have no `main`).
pub fn check_with(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
) -> (Option<hir::Program>, Diagnostics) {
    let (out, diags) = generating::on_sema_thread(|budget| {
        check_on_current_thread(modules, root, opts, &[], None, None, budget)
    });
    generating::program_or_demand_error(out, diags)
}

/// [`check_with`] of modules some of which the parser had to recover (`recovered`: their
/// indices in `modules` with their source text), for `velt check` to report the errors of the
/// other modules too. A name imported from a recovered module (directly or through re-exports)
/// that it doesn't declare but whose source has that word may be a declaration the parser
/// dropped: importing and using it reports nothing. The caller drops the diagnostics located in
/// recovered modules (their syntax errors come first). Never builds a program. `loads` serves
/// the std modules the check demands, as for a check of a program that loaded cleanly: the load
/// left them to it (`velt_common::std_hooks::ON_DEMAND_MODULES`), and without it a `hookCall`
/// reached would report its hook as not loaded (#3150).
pub fn check_recovered(
    modules: &[SourceModule],
    root: usize,
    opts: CheckOptions,
    recovered: &[(usize, &str)],
    loads: Option<Loads>,
) -> Diagnostics {
    generating::on_sema_thread(|budget| {
        check_on_current_thread(modules, root, opts, recovered, None, loads, budget).1
    })
}

pub(crate) use analysis::{
    analyze, analyze_after_phase, analyze_bodies, demanded, error_count, retry_sharing,
};
