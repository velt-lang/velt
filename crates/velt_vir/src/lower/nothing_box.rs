//! `null` and `undefined` as an `any`: one immortal box (`Cx::nothing_box`), so neither costs an
//! allocation, a share gives the same box back, and its drop frees nothing. A comparison with
//! the literal (`x === undefined`, `x == null`) makes no box at all: it reads the tag of the
//! table `x` has (any_eq.rs).
//!
//! Boxes of the same type (`Option<bool>`) still come from the heap where a value of it is moved
//! into an interface value or cloned, so what frees or shares one asks whether it is the immortal
//! one.

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::glue::VtableKey;
use super::Cx;
use crate::lower::FnLower;
use crate::vir::{BinOp, Const, Operand, Place, Rvalue, Ty};

/// Is `e` the literal `null` or `undefined`, or one made dynamic?
pub(super) fn nothing_lit(e: &hir::Expr) -> bool {
    match &e.kind {
        hir::ExprKind::Lit(hir::Lit::Null) => true,
        hir::ExprKind::ToDyn { expr, .. } => nothing_lit(expr),
        _ => false,
    }
}

impl Cx<'_> {
    /// Is `ty` the type `null` and `undefined` have inside an `any`, `Option<bool>` (sema
    /// `dynamic_nothing_ty`)?
    pub(super) fn nothing_box_ty(&mut self, ty: TyId) -> bool {
        match self.kind(ty) {
            TyKind::Option(b, _) => matches!(self.kind(b), TyKind::Bool),
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// Which nothing the literal `e` made dynamic (`ToDyn`) is; `None` for any other operand.
    pub(super) fn nothing_lit_of(&mut self, e: &hir::Expr) -> Option<Nothing> {
        let hir::ExprKind::ToDyn { expr, .. } = &e.kind else {
            return None;
        };
        let t = self.sub(expr.ty);
        match self.cx.kind(t) {
            TyKind::Option(_, n) if nothing_lit(expr) => Some(n),
            _ => None,
        }
    }

    /// The data pointer and the table of `null` or `undefined` (the type `cty`,
    /// `Cx::nothing_box_ty`) as an `any` or `unknown`.
    pub(super) fn nothing_parts(&mut self, cty: TyId, impl_index: u32) -> Vec<Operand> {
        let data = Operand::Const(Const::Static(self.cx.nothing_box()), Ty::Ptr);
        let desc = self.vtable_addr(VtableKey::Impl(impl_index, cty));
        vec![data, desc]
    }

    /// `data`, a box of a `Cx::nothing_box_ty`, where it is the immortal one, else what `other`
    /// makes of it.
    pub(super) fn nothing_box_or(
        &mut self,
        data: Operand,
        other: impl FnOnce(&mut Self, Operand) -> Operand,
    ) -> Operand {
        let out = Place::local(self.temp(Ty::Ptr));
        self.assign(out.clone(), Rvalue::Use(data.clone()));
        let done = self.new_block();
        let heap = self.not_nothing_box(data.clone());
        self.when(heap, done);
        let v = other(self, data);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Frees the box `data` of an interface value of type `ty` that is not counted, its value
    /// moved out or dropped: the immortal box stays.
    pub(super) fn dyn_box_free(&mut self, data: Operand, ty: TyId) {
        let vt = self.cx.ty(ty);
        if !self.cx.nothing_box_ty(ty) {
            return self.free(data, vt);
        }
        let done = self.new_block();
        let heap = self.not_nothing_box(data.clone());
        self.when(heap, done);
        self.free(data, vt);
        self.goto(done);
        self.switch_to(done);
    }

    fn not_nothing_box(&mut self, data: Operand) -> Operand {
        let s = Operand::Const(Const::Static(self.cx.nothing_box()), Ty::Ptr);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, data, s))
    }
}
