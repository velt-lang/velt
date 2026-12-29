//! What a method that glue calls (a class's `toString`) throws: its callers take no error.

use crate::ctx::Ctx;
use crate::hir::{self, TyId};

impl Ctx<'_> {
    /// The error type `t` inferred for function `d`, or nothing when `d` is a method glue calls,
    /// which cannot throw (`hooks::cannot_throw`), in a program whose calls through `any` throw:
    /// lowering reports what they throw as uncaught where it leaves the method (velt_vir
    /// `route_error`), as in a program that converts no throwing function. A method the check
    /// without the flag found throwing keeps its error type: it is the compile error it is there
    /// ([`Ctx::without_any_calls`]).
    pub(crate) fn kept_errors(&mut self, d: hir::DefId, t: Option<TyId>) -> Option<TyId> {
        let common = super::common::common();
        let sets = common.sets;
        if t.is_none() || self.any_type().is_none() || !(sets || self.any_calls_flagged()) {
            return t;
        }
        match crate::hooks::cannot_throw(self, d) {
            false => return t,
            true if common.rules => return super::own_clauses::certain(self, d),
            true if sets => return self.certain_error(d),
            true => {}
        }
        let at = self.fn_info(d).name_span;
        // `found` holds the seeds' and what this check's inference without the flag found.
        t.filter(|_| self.fn_sites.found.base_reported.contains(&at))
    }
}
