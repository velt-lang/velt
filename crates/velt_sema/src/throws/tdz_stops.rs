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
