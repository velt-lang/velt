//! A `const` read before its declaration ran throws JavaScript's `ReferenceError`
//! (`body::late_consts`), so a closure reading one throws it. Where such a closure, or one
//! calling it, is used as a function type that allows no `ReferenceError` (a
//! `PerformanceObserver` callback, a stored sort comparator, a promise executor), its value would
//! not convert: the program is checked again with those constants' reads stopping the program
//! there, as an uncaught error does, which throws nothing (#4408). Such a program compiles as it
//! did before the reads threw.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId, TyKind};

impl Ctx<'_> {
    /// Check the program again with the reads of the late `const`s `decls` (by name span)
    /// stopping the program instead of throwing. True when the program is checked again (that
    /// adds any, and this is not the last check), which drops this check's reports.
    pub(crate) fn seed_tdz_stops(&mut self, decls: &FxHashSet<Span>) -> bool {
        let mut grew = false;
        for d in decls {
            grew |= self.fn_sites.found.tdz_stops.insert(*d);
        }
        if grew { crate::units::at::grew(line!(), file!(), ""); }
        self.fn_sites.grew |= grew;
        if grew {
            // What this check's sets took from those reads' errors goes when the next check
            // starts (`FnSites::grown`): it infers them again, a `ReferenceError` thrown
            // otherwise included.
            self.fn_sites.tdz_strip = self.prelude_adt("ReferenceError");
        }
        grew && !self.fn_sites.last
    }

    /// The late `const`s (by name span) whose `ReferenceError` function `d` throws: its own
    /// reads before their declarations, and those of the functions it calls. Not the other
    /// late `const`s of the program: stopping their reads would end it where a `catch` takes
    /// their errors (#4505). Every late `const` read in this check when a call through a
    /// function value or an interface may throw such an error, whose function can't be told.
    pub(crate) fn tdz_decls_of(&mut self, d: DefId) -> FxHashSet<Span> {
        let mut out = FxHashSet::default();
        let mut seen = FxHashSet::default();
        let mut todo = vec![d];
        while let Some(f) = todo.pop() {
            if !seen.insert(f) {
                continue;
            }
            let Some(info) = self.try_fn(f) else {
                continue;
            };
            for s in info.throw_srcs.clone() {
                match s {
                    ThrowSrc::Direct(_, at) => {
                        out.extend(self.fn_sites.tdz_reads.get(&at).copied());
                    }
                    ThrowSrc::Call(g, ..) => todo.push(g),
                    ThrowSrc::Indirect(..) | ThrowSrc::Slot { .. }
                        if self.src_reference_error(&s) =>
                    {
                        // Through a value read from a known site: the closures stored there.
                        let site = match s {
                            ThrowSrc::Indirect(_, site, _) => site,
                            _ => None,
                        };
                        let stored = site
                            .map(|at| self.closures_stored_at(at))
                            .unwrap_or_default();
                        if stored.is_empty() {
                            return self.fn_sites.tdz_thrown.clone();
                        }
                        todo.extend(stored);
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Does throw source `s` take a `ReferenceError`?
    fn src_reference_error(&mut self, s: &ThrowSrc) -> bool {
        let t = super::infer::src_final(self, s);
        let members = t.map(|t| self.error_members(t)).unwrap_or_default();
        members.iter().any(|m| self.is_reference_error(*m))
    }

    /// The closures created for the function type written at site `at`.
    fn closures_stored_at(&self, at: Span) -> Vec<DefId> {
        let defs = self.fn_sites.closure_defs.iter();
        defs.filter(|(_, s)| **s == at).map(|(d, _)| *d).collect()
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
