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
use velt_sema::hir::{self, DecoratorTarget, Def, DefId};

use super::replaceable::Scan;
use super::whole::Whole;
use crate::lower::record::Overview;

/// Per definition, whether it is loose; `scans` says what each with code calls by name and uses as a
/// value.
pub(super) fn of_program(hir: Whole<'_>, scans: &[(DefId, Scan)], o: Overview<'_>) -> Vec<bool> {
    let defs = hir.all_defs(o);
    let entry = hir.entry();
    // Without an entry (a library) anyone may call anything.
    if entry.is_none() {
        return vec![true; defs.len()];
    }
    let called: FxHashSet<DefId> = (scans.iter())
        .flat_map(|(_, s)| &s.calls)
        .map(|c| c.def)
        .collect();
    let mut used: FxHashSet<DefId> = (scans.iter())
        .flat_map(|(_, s)| &s.taken)
        .copied()
        .collect();
    used.extend(hir.c_exports().all(o).iter().map(|e| e.def));
    used.extend(hir.decorators().all(o).filter_map(|(t, _)| match t {
        DecoratorTarget::Def(d) | DecoratorTarget::Param(d, _) => Some(*d),
        DecoratorTarget::Field(..) => None,
    }));
    let by_name = |d: DefId, f: &hir::FnDef| {
        !f.is_async
            && !f.is_generator
            && f.self_ty.is_none()
            && f.captures.is_empty()
            && !f.name.starts_with("std/")
            && called.contains(&d)
            && !used.contains(&d)
    };
    let mut loose = vec![false; defs.len()];
    let mut work = vec![];
    for (i, def) in defs.iter().enumerate() {
        let d = DefId(i as u32);
        let once = entry == Some(d) && !used.contains(&d);
        if !matches!(def, Def::Fn(f) if once || by_name(d, f)) {
            loose[i] = true;
            work.push(i);
        }
    }
    let of: FxHashMap<usize, &Scan> = (scans.iter()).map(|(d, s)| (d.0 as usize, s)).collect();
    while let Some(i) = work.pop() {
        for c in of.get(&i).into_iter().flat_map(|s| &s.calls) {
            let to = c.def.0 as usize;
            if !std::mem::replace(&mut loose[to], true) {
                work.push(to);
            }
        }
    }
    loose
}
