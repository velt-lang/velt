//! `Intrinsic::NativeThreads` (#2187 step 6b): the most threads a C library's pool runs as the
//! manifests set it, a constant of the build (`LowerOptions::native_threads`).

use velt_sema::hir::{self, TyId};

use super::FnLower;
use crate::vir::{Const, Operand};

impl FnLower<'_, '_> {
    /// `nativeThreads(library)` of type `ty`: the size the manifests give `library`'s pool, 0
    /// where they give none. `library` is the string literal sema writes in an async C function's
    /// wrapper; any other argument (std is the only caller) gives 0.
    pub(super) fn native_threads(&mut self, library: &hir::Expr, ty: TyId) -> Operand {
        let n = match &library.kind {
            hir::ExprKind::Lit(hir::Lit::Str(l)) => (self.cx.native_threads.iter())
                .find(|(name, _)| name == l)
                .map_or(0, |(_, n)| *n),
            _ => 0,
        };
        Operand::Const(Const::Int(n as i128), self.vty(ty))
    }
}
