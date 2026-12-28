//! The code of the program that may run in a call of a function that isn't known: a function
//! value from a field, an element or a `let`, or a method chosen at run time. Such a call can give
//! a field another value only when some of this code does (replaceable.rs).
//!
//! A function that is only ever called by name is not in it by itself, nor is the entry (the
//! modules' own statements), which nothing runs a second time unless it is called or used as a
//! value too. Everything else is: a closure or a function used as a value, methods, accessors and constructors, which
//! dispatch, a hook (`toString`, `[Symbol.dispose]`) or `any` may run, async functions and
//! generators, exported and decorated functions, all of std, and the first values of fields and
//! module variables. So is what any of these calls by name.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DecoratorTarget, DefId};

use super::replaceable::Scan;
use super::whole::Whole;
use crate::lower::record::Overview;

/// May `f` be a function that is only ever called by name (module docs)?
pub(super) fn may_be_named(f: &hir::FnDef) -> bool {
    !f.is_async
        && !f.is_generator
        && f.self_ty.is_none()
        && f.captures.is_empty()
        && !f.name.starts_with("std/")
}

/// The definitions with code that are loose; `scans` says what each of these calls by name and uses as
/// a value.
pub(super) fn of_program(
    hir: Whole<'_>,
    scans: &FxHashMap<DefId, Scan>,
    o: Overview<'_>,
) -> FxHashSet<DefId> {
    let entry = hir.entry();
    // Without an entry (a library) anyone may call anything.
    if entry.is_none() {
        return scans.keys().copied().collect();
    }
    let called: FxHashSet<DefId> = scans
        .values()
        .flat_map(|s| &s.calls)
        .map(|c| c.def)
        .collect();
    let mut used: FxHashSet<DefId> = scans.values().flat_map(|s| &s.taken).copied().collect();
    used.extend(hir.c_exports().all(o).iter().map(|e| e.def));
    used.extend(hir.decorators().all(o).filter_map(|(t, _)| match t {
        DecoratorTarget::Def(d) | DecoratorTarget::Param(d, _) => Some(*d),
        DecoratorTarget::Field(..) => None,
    }));
    // The entry, and a function only ever called by name.
    let held = |d: DefId, s: &Scan| {
        !used.contains(&d) && (entry == Some(d) || s.named && called.contains(&d))
    };
    let mut work: Vec<DefId> = (scans.iter())
        .filter(|(d, s)| !held(**d, s))
        .map(|(d, _)| *d)
        .collect();
    let mut loose: FxHashSet<DefId> = work.iter().copied().collect();
    while let Some(d) = work.pop() {
        for c in scans.get(&d).into_iter().flat_map(|s| &s.calls) {
            if loose.insert(c.def) {
                work.push(c.def);
            }
        }
    }
    loose
}
