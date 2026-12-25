//! `(x as C).n` of an `any` `x`, `C` a class and `n` a number or a boolean: read where it is.
//!
//! Sema shares `x` for the conversion, which consumes its operand (any_borrowed.rs "Reads without a
//! share"). An `any` holding an instance of `C` holds the object itself, so the field is read
//! through `x`, as `y.n` of a `C` is: nothing runs between the test and the read that could free the
//! object. Besides the count's two writes this saves a release of an object that stays shared, which
//! would put one the cycle collector tracks into its set (rc_tracked.rs). Any other value converts
//! as before, on a share of `x`, and is dropped once the field is read.

use velt_sema::hir::{self, Intrinsic, TyId, TyKind};

use super::operand::proj;
use super::place::number;
use super::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Field `index` of `base` read without a count (module docs), or `None`.
    pub(super) fn any_field_read(
        &mut self,
        base: &hir::Expr,
        bty: TyId,
        index: u32,
    ) -> Option<Operand> {
        let (a, x) = converted_share(base)?;
        let from = self.sub(x.ty);
        let class = matches!(self.cx.kind(bty), TyKind::Adt(..)) && self.cx.is_class(bty);
        if !class || self.cx.ty(bty) != Ty::Ptr || self.cx.mentions_ph(bty) {
            return None;
        }
        if !self.cx.is_dynamic(from) || self.frozen_root(x) || self.cx.view_site(a.span) {
            return None;
        }
        let fty = self.cx.member_ty(bty, index);
        let vt = self.cx.ty(fty);
        if !number(vt) || self.unset_tested(bty, index) {
            return None;
        }
        let v = self.expr(x);
        if self.dead() {
            return Some(self.zero_value(vt));
        }
        let p = self.place_of(v, from);
        let out = Place::local(self.temp(vt));
        let (own, other, done) = (self.new_block(), self.new_block(), self.new_block());
        let holds = self.any_holds_own(&p, from, bty);
        self.branch(holds, own, other);
        self.switch_to(own);
        let object = self.operand_place(Operand::Copy(proj(&p, Proj::Field(0))), Ty::Ptr);
        let field = self.field_place(&object, bty, index);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(field)));
        self.goto(done);
        self.switch_to(other);
        let copy = self.share_value(Operand::Copy(p), from);
        let fvt = self.cx.ty(from);
        let copy = Place::local(self.copy_to_temp(copy, fvt));
        let v = self.any_unbox(&copy, from, bty);
        if !self.dead() {
            let v = Place::local(self.copy_to_temp(v, Ty::Ptr));
            let field = self.field_place(&v, bty, index);
            self.assign(out.clone(), Rvalue::Use(Operand::Copy(field)));
            self.drop_glue(v, bty);
            self.goto(done);
        }
        self.switch_to(done);
        Some(Operand::Copy(out))
    }
}

/// `Share(x)` and `x` of the conversion `AnyTo(Share(x))`.
fn converted_share(e: &hir::Expr) -> Option<(&hir::Expr, &hir::Expr)> {
    let a = operand(e, Intrinsic::AnyTo)?;
    Some((a, operand(a, Intrinsic::Share)?))
}

/// `a` of the call `op(a)`.
fn operand(e: &hir::Expr, op: Intrinsic) -> Option<&hir::Expr> {
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(i),
            args,
        } if *i == op => args.first(),
        _ => None,
    }
}
