//! An `Error`'s `cause` may hold a value of any type, so an error could hold a part of the value a
//! lock protects. In a program that never names a `cause`, no error has one: there an `Error`
//! holds its name, message and stack, nothing of a lock.

use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::names_cause::{holds_cause, names_cause};

/// Is class `d` what holds an error's `cause`, in a program that gives none?
pub(super) fn holds_no_cause(cx: &Ctx, d: DefId) -> bool {
    holds_cause(cx, d) && !names_cause(cx)
}
