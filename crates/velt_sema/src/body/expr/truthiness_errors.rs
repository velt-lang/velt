//! The error for a value that is not a condition (`truthiness.rs`): TypeScript's TS1345 for
//! `void`, and Velt's own for the types it doesn't test (a `Result`, a SIMD vector).

use velt_common::Diagnostic;

use crate::body::FnCx;
use crate::hir::{self, TyKind};

impl FnCx<'_, '_> {
    /// "an expression of type `T` cannot be tested for truthiness", with what to write instead.
    pub(super) fn report_condition(&mut self, h: &hir::Expr) {
        let found = self.cx.display(h.ty);
        let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let note = match self.cx.ty.kind(t) {
            TyKind::Unit => "a `void` value is never a condition",
            TyKind::Simd(_) => "test a mask with `.any()` or `.all()`: `a.eq(b).all()`",
            _ => "compare explicitly, e.g. with `===`",
        };
        let d = Diagnostic::error(
            format!("an expression of type `{found}` cannot be tested for truthiness"),
            h.span,
        )
        .with_note(note);
        self.cx.error(d);
    }
}
