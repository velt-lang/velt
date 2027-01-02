//! Ownership passes over the checked HIR (after every body is checked, before the move
//! dataflow): [`local_closures`] first makes closures held in a `const` and only called
//! non-escaping, and [`local_async`] decides which async closures stay on their task;
//! [`infer`] decides which params / receivers / pattern bindings take ownership or are
//! modified ([`evidence`], [`mutation`]) and patches call sites accordingly ([`patch`],
//! [`finish`]); [`fn_values`] keeps borrowed closures from outliving the call they were
//! passed to; [`validate`] rejects moves out of borrowed places;
//! [`soft`] turns async-call arguments that must not be moved into shares, and [`shares`]
//! makes every move of a shared value soft (semantics stage 2); [`exclusive`]
//! rejects calls where a place the callee may modify is reachable through another
//! argument; [`boundary`] rejects resources that `spawn` would have to copy, [`locked`]
//! checks what `Mutex.with` callbacks let past the lock, and [`many`] (last) closures callable
//! from several threads at once that would share one.

pub(crate) mod again;
mod answers;
mod boundary;
pub(crate) mod by_program;
mod cells;
mod closure_names;
pub(crate) mod derived;
mod evidence;
pub(crate) mod exclusive;
pub(crate) use exclusive::code_written;
pub(crate) use std_callers::patch_body;
mod finish;
mod fn_values;
mod hidden_entries;
mod infer;
mod kept_closures;
mod kept_fns;
mod leases;
mod local_async;
pub(crate) mod local_closures;
pub(crate) mod locked;
mod many;
mod mutation;
mod own_rings;
mod patch;
pub(crate) mod reach;
mod shares;
mod soft;
pub(crate) use soft::make_share;
mod std_callers;
mod using_held;
mod validate;
mod worklist;

pub(crate) use boundary::check_boundaries;

/// What errors about a value that would cross to another thread say, each of them one of these:
/// `crate::rounds` knows them by it.
pub(crate) const MUST_STAY: &str = "so it must stay on the task that created it";
pub(crate) const RUNS_ELSEWHERE: &str = "and it runs on other threads";
pub(crate) use cells::{
    assignment_in, box_cells, boxable_local, enclosing_fns_in, unshareable_note, Unshareable,
    NESTED_ASSIGN,
};
pub(crate) use exclusive::check_exclusive;
pub(crate) use hidden_entries::sync_hidden_entries;
pub(crate) use infer::infer_modes;
pub(crate) use kept_closures::kept_closures;
pub(crate) use kept_fns::{creates_no_closure, KeptFns};
pub(crate) use leases::check_leases;
pub(crate) use local_async::components;
pub(crate) use local_async::{
    app_props, captures_left, check_changes_after_handover, check_crossing_changes,
    check_spawned_changes, closure_changes_of, infer_local_async, libraries_left, literals_tell,
    record_changed_captures, subclass_map, subclasses_from, subclasses_now, Crossing, KeptCaptures,
    Libraries, ValueInstall, WholeProgram,
};
pub(crate) use local_async::{dynamic_classes, made_with, MadeWith};
pub(crate) use local_closures::{demote_local_closures, held_closures, held_closures_by};
pub(crate) use locked::{
    check_locked, of_unit as locked_of_unit, OfUnit as LockedOfUnit, WeakCrossings,
};
pub(crate) use many::{check_closure as check_copied_closure, check_many_threads, Copied};
pub(crate) use own_rings::box_own_rings;
pub(crate) use patch::{kept_of_initializer, roots_global};
pub(crate) use shares::soften_moves;
pub(crate) use soft::clone_reused;
pub(crate) use std_callers::{of_unit as std_calls_of_unit, Calls as StdCalls};
pub(crate) use validate::validate_moves;
