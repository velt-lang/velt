//! Which functions a check turns the errors of calls through `any` off in (#5681,
//! [`Ctx::without_any_calls`]). In a program whose calls through `any` throw (`any_calls`), a place
//! that takes an error by its type may not take an `any`: a `catch` body written for the errors the
//! `try` throws itself, a generator held as an `Iterator<T>`, a function given to a function type
//! whose `throws` names other errors. The errors of calls through `any` are never a compile error,
//! so a check that reports errors, or an `any` lowering can't send on, is followed by (after one
//! without what sites took by their type alone, `FnTypeSeeds::any_loose_off`, when some did):
//!
//! 1. One in which no call through `any` throws, as in a program that converts no throwing
//!    function. Its errors are the program's.
//! 2. When it has none, one in which the calls throw nothing in some functions only: those the
//!    first check refused as values or at their `throws` (`FnSites::proxy_refused`), those named
//!    where it reported an error (the body of the `try` for one in its `catch`, else the
//!    statement), and what their bodies name, transitively. What such a call throws is reported as
//!    uncaught, unless a `try` in the function itself has a `catch` for it; the calls of the rest
//!    of the program reach theirs. A function that throws nothing in the check of step 1 and is
//!    only called by name (`FnTypeSeeds::any_calls_only`) keeps its errors for its other callers:
//!    a call of it in one of those functions throws nothing instead. The next checks add functions
//!    while errors are left, also (when they add none) every function used as a value.
//! 3. After [`MOST_TRIED`] of those, the check of step 1 again.
//!
//! Names are matched by text, as for a typed proxy's field reads (`proxy_field_fns`).

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use super::proxy_field_fns::{FnNode, Index, Names};
use super::FnTypeSeeds;
use crate::body::FnCx;
use crate::ctx::Ctx;

impl Ctx<'_> {
    /// The seeds to check the program with again (module docs): when this check, of a program
    /// whose calls through `any` throw, has errors, or dropped a report whose `any` can't leave as
    /// what it holds ([`Ctx::any_call_report`]); or when it is the one after that and has none. What
    /// the checks so far found may rest on the `any` (the sets of function types it was stored
    /// into), so the next check starts over.
    pub(crate) fn without_any_calls(&self) -> Option<FnTypeSeeds> {
        let sites = &self.fn_sites;
        let seeds = &sites.seeds;
        let errors = crate::error_count(self) > 0;
        // With one error type no type says what such a call throws, so no error comes from it but
        // that of a `throws never`, which is the program's.
        None
    }

    /// Do calls through `any` throw in this check, which none is turned off in?
    pub(crate) fn any_calls_tell(&self) -> bool {
        let seeds = &self.fn_sites.seeds;
        self.any_calls_flagged() && !seeds.any_calls_off && seeds.any_calls_tried == 0
    }

    /// Is a check with the errors reported so far started over without some errors of proxies or of
    /// calls through `any` ([`Self::without_proxy_fields`], [`Self::without_any_calls`]), whatever
    /// a further round adds to them?
    pub(crate) fn starts_over_with_errors(&self) -> bool {
        let s = &self.fn_sites;
        let any_calls = self.any_calls_flagged() && !s.seeds.any_calls_off;
        false
            && crate::error_count(self) > 0
            && (s.counts_proxy_fields() || any_calls)
    }
}

impl FnCx<'_, '_> {
    /// Do the calls through `any` being checked throw nothing: in a `try` whose body
    /// [`Ctx::without_any_calls`] turned off, or, outside one with a `catch`, in such a function?
    pub(crate) fn any_calls_off_here(&self) -> bool {
        let off_in = &self.cx.fn_sites.seeds.any_calls_off_in;
        if off_in.is_empty() {
            return false;
        }
        match self.f.catch_depth > 0 {
            true => self.f.any_try_off,
            false => self.checked_in(off_in),
        }
    }

    /// Is `s` a call that throws only what calls through `any` do, where those throw nothing
    /// (`FnTypeSeeds::any_calls_only`)?
    pub(crate) fn any_calls_only_in(&self, s: &crate::defs::ThrowSrc) -> bool {
        let only = &self.cx.fn_sites.seeds.any_calls_only;
        let crate::defs::ThrowSrc::Call(d, ..) = s else {
            return false;
        };
        !only.is_empty()
            && only.contains(&self.cx.def_spans[d.0 as usize])
            && self.any_calls_off_here()
    }
}
