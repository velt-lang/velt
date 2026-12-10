//! Rest wrappers (#4412, `hir::FnWrapped::Rest`): `Intrinsic::IsRestWrapper` and
//! `Intrinsic::RestOf`, which a conversion of a `() => R` to a type taking parameters uses to pass
//! them on to the rest function such a wrapper calls (velt_sema `rest_wrappers.rs`).
//!
//! A rest wrapper's value has the wrapper bit, and its environment the wrapper header with kind
//! `KIND_REST` (fn_wrappers.rs), in a program that makes one and tests for one
//! (`Boxing::rest_wrappers`; also in one that compares function values, `Boxing::fn_wrappers`).
//! In any other program the test is false: an `if` on it is its other branch alone, and the `any`
//! apply slot of a `() => R` calls the function as it is.

use velt_sema::hir::{self, TyId, TyKind};

use super::super::operand::proj;
use super::super::{cint, FnLower};
use super::fn_wrappers::{KIND, KIND_REST, WRAPPED};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Is `cond` an `IsRestWrapper` test in a program where no value is a rest wrapper? Its `if`
    /// is its other branch alone.
    pub(in crate::lower) fn no_rest_wrappers(&mut self, cond: &hir::Expr) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::IsRestWrapper),
            ..
        } = &cond.kind
        else {
            return false;
        };
        self.cx.note_rest_unwrap();
        !self.cx.boxing.rest_wrappers
    }

    /// In the apply slot of a function value at `fp` of type `ty` held as `any`: when `ty` is a
    /// `() => R` and the value a rest wrapper, its rest function called with every argument (the
    /// slot returns there); code after this runs for any other value.
    pub(in crate::lower) fn any_apply_rest(
        &mut self,
        fp: &Place,
        ty: TyId,
        (argv, argc): (crate::vir::Local, crate::vir::Local),
        out: &Place,
    ) {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        } = self.cx.kind(ty)
        else {
            return;
        };
        let Some(unknown) = self.cx.hir.unknown else {
            return;
        };
        if !params.is_empty() {
            return;
        }
        self.cx.note_rest_unwrap();
        if !self.cx.boxing.rest_wrappers {
            return;
        }
        let elem = self.cx.intern(TyKind::Dyn(unknown, vec![]));
        let array = self.cx.intern(TyKind::Array(elem));
        let o_ty = self.cx.intern(TyKind::FnPtr {
            params: vec![array],
            ret,
            throws,
            rest: true,
        });
        let is = self.rest_wrapper_test(fp);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let inner = self.wrapped_place(fp);
        self.any_apply_value(&inner, o_ty, false, argv, argc, out);
        self.switch_to(no);
    }

    /// The place of the value the wrapper at `fp` wraps (in its environment).
    fn wrapped_place(&mut self, fp: &Place) -> Place {
        let env = Operand::Copy(proj(fp, Proj::Field(1)));
        let bare = self.untag_env(env);
        let wa = self.cx.wrapper_env_agg();
        let ep = self.operand_place(bare, Ty::Ptr);
        proj(&proj(&ep, Proj::Deref(Ty::Agg(wa))), Proj::Field(WRAPPED))
    }

    /// `IsRestWrapper(f)`: whether the function value `f` (borrowed) has the wrapper bit and a
    /// header of kind `KIND_REST`.
    pub(in crate::lower) fn is_rest_wrapper(&mut self, f: &hir::Expr) -> Operand {
        self.cx.note_rest_unwrap();
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        if !self.cx.boxing.rest_wrappers {
            let _ = self.expr(f);
            return no;
        }
        let place = self.place_expr(f);
        if self.dead() {
            return no;
        }
        self.rest_wrapper_test(&place)
    }

    /// Whether the function value at `fp` has the wrapper bit and a header of kind `KIND_REST`.
    fn rest_wrapper_test(&mut self, fp: &Place) -> Operand {
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(no));
        let env = Operand::Copy(proj(fp, Proj::Field(1)));
        let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(env));
        let bit = self.env_bit(env.clone());
        let tagged = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, bit.clone(), cint(0, Ty::I64)),
        );
        let (wrapper, done) = (self.new_block(), self.new_block());
        self.branch(tagged, wrapper, done);
        self.switch_to(wrapper);
        let bare = self.env_without(env, bit);
        let wa = self.cx.wrapper_env_agg();
        let ep = self.operand_place(bare, Ty::Ptr);
        let kind = Operand::Copy(proj(
            &proj(&ep, Proj::Deref(Ty::Agg(wa))),
            Proj::Field(KIND),
        ));
        let rest = cint(KIND_REST, Ty::Ptr);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, rest));
        self.assign(out.clone(), Rvalue::Use(is));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// `RestOf(f)`: the function value the rest wrapper `f` (borrowed) wraps, shared, of type
    /// `ty`. Reached only where `IsRestWrapper(f)` is true.
    pub(in crate::lower) fn rest_of(&mut self, f: &hir::Expr, ty: TyId) -> Operand {
        let place = self.place_expr(f);
        let ca = self.cx.closure_agg();
        if self.dead() || !self.cx.boxing.rest_wrappers {
            // No value is a rest wrapper: never reached.
            return self.rvalue_temp(
                Ty::Agg(ca),
                Rvalue::Aggregate(ca, vec![cint(0, Ty::Ptr), cint(0, Ty::Ptr)]),
            );
        }
        let inner = self.wrapped_place(&place);
        let inner = self.rvalue_temp(Ty::Agg(ca), Rvalue::Use(Operand::Copy(inner)));
        let t = self.sub(ty);
        let v = self.share_value(inner, t);
        self.own_value(v, t)
    }
}
