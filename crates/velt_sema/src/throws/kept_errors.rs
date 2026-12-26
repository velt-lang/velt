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
        if t.is_none() || self.any_type().is_none() {
            return t;
        }
        match crate::hooks::cannot_throw(self, d) {
            false => t,
            true => super::own_clauses::certain(self, d),
        }
    }
}
