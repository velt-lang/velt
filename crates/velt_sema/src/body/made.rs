//! The plain expressions a body's check makes, and what it knows of a local.

use velt_common::Span;

use super::{FnCx, LocalKind};
use crate::hir::{self, LocalId, TyId};

impl FnCx<'_, '_> {
    pub fn mk(&self, kind: hir::ExprKind, ty: TyId, span: Span) -> hir::Expr {
        hir::Expr { kind, ty, span }
    }

    /// Error-typed placeholder expression.
    pub fn error_expr(&self, span: Span) -> hir::Expr {
        self.mk(hir::ExprKind::Lit(hir::Lit::Unit), self.cx.ty.error, span)
    }

    pub fn unit_expr(&self, span: Span) -> hir::Expr {
        self.mk(hir::ExprKind::Lit(hir::Lit::Unit), self.cx.ty.unit, span)
    }

    pub fn local_ty(&self, l: LocalId) -> TyId {
        self.f.locals[l.0 as usize].ty
    }

    pub fn local_kind(&self, l: LocalId) -> LocalKind {
        self.f.kinds[l.0 as usize]
    }
}
