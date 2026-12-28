//! What a checked expression's value is asked of its type (its members, its errors, its nothing, its
//! width), and the types that answer no to all of it, which most values have.

use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Has a value of type `t` nothing for [`Self::found_typed`] and [`Self::read_as_typed`]?
    pub(super) fn is_everyday(&self, t: TyId) -> bool {
        [self.cx.ty.f64, self.cx.ty.str_, self.cx.ty.bool_].contains(&t)
    }

    /// The value `h` as its expression gives it.
    pub(super) fn found_typed(&mut self, h: hir::Expr) -> hir::Expr {
        // A value typed by error-set variables (a rejection reason): its set must be known
        // (`throws::var_known`).
        self.cx.value_typed_by_vars(h.ty);
        // A check by units: std's traps as this round's seeds give them (`seeded_trap_value`).
        self.seeded_trap_value(h)
    }

    /// The value `h` of the expression at `at` as its type is read in the program's code.
    pub(super) fn read_as_typed(&mut self, h: hir::Expr, at: Span) -> hir::Expr {
        // An `f32` that the body joins with a number (`number_reads`).
        let h = self.read_as_number(h, at);
        // An integer from the standard library is a number in user code (`numbers`).
        let h = self.std_number(h);
        // An `any | null` (a generic `T | undefined` with `T = any`: `Map.get`, `find`, an
        // optional field) is an `any` in user code, as in TypeScript.
        let h = self.collapse_dynamic_option(h);
        // A generic union holding `null` / `undefined` through a member, in its written form.
        self.flatten_hidden_nothings(h)
    }
}
