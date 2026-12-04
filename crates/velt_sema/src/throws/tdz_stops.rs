//! A `const` read before its declaration ran throws JavaScript's `ReferenceError`
//! (`body::late_consts`), so a closure reading one throws it. Where such a closure, or one
//! calling it, is used as a function type that allows no `ReferenceError` (a
//! `PerformanceObserver` callback, a stored sort comparator, a promise executor), its value would
//! not convert: the program is checked again with those constants' reads stopping the program
//! there, as an uncaught error does, which throws nothing (#4408). Such a program compiles as it
//! did before the reads threw.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::fn_types::Portable;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// Check the program again with the reads of the late `const`s `decls` (by name span)
    /// stopping the program instead of throwing. True when the program is checked again (that
    /// adds any, and this is not the last check), which drops this check's reports.
    pub(crate) fn seed_tdz_stops(&mut self, decls: &FxHashSet<Span>) -> bool {
        let mut grew = false;
        for d in decls {
            grew |= self.fn_sites.found.tdz_stops.insert(*d);
        }
        self.fn_sites.grew |= grew;
        if grew {
            // What this check inferred from those reads' errors goes: the next check infers
            // the sets again, a `ReferenceError` thrown otherwise included.
            if let Some(re) = self.prelude_adt("ReferenceError") {
                let keep = |p: &Portable| !matches!(p, Portable::Def(d, ..) if *d == re);
                let found = &mut self.fn_sites.found;
                let sets = (found.sites.values_mut())
                    .chain(found.hints.values_mut().map(|h| &mut h.1))
                    .chain(found.slots.values_mut().map(|h| &mut h.1));
                for set in sets {
                    set.retain(keep);
                }
            }
        }
        grew && !self.fn_sites.last
    }

    /// Do the reads of late `const` `decl` stop the program instead of throwing?
    pub(crate) fn tdz_stops(&self, decl: Span) -> bool {
        self.fn_sites.seeds.tdz_stops.contains(&decl)
    }

    /// Is error type `m` JavaScript's `ReferenceError`?
    pub(crate) fn is_reference_error(&self, m: TyId) -> bool {
        let d = self.prelude_adt("ReferenceError");
        matches!(self.ty.kind(m), TyKind::Adt(a, _) if Some(*a) == d)
    }
}
