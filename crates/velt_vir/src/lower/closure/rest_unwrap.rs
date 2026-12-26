//! Rest wrappers (#4412, `hir::FnWrapped::Rest`): `Intrinsic::IsRestWrapper` and
//! `Intrinsic::RestOf`, which a conversion of a `() => R` to a type taking parameters uses to pass
//! them on to the rest function such a wrapper calls (velt_sema `rest_wrappers.rs`).
//!
//! A rest wrapper's value has the wrapper bit, and its environment the wrapper header with kind
//! `KIND_REST` (fn_wrappers.rs), in a program that makes one and tests for one
//! (`Boxing::rest_wrappers`; also in one that compares function values, `Boxing::fn_wrappers`).
//! In any other program the test is false: an `if` on it is its other branch alone, and the `any`
//! apply slot of a function type calls the function as it is.
//!
//! A hidden arrow or method value (`hir::FnWrapped::Hidden`, #4681, kind `KIND_HIDDEN`) and a
//! hidden wrapper (`HiddenLocal`, `HiddenFn`, kind `KIND_HIDDEN_WRAP`, one of an `any`
//! `KIND_HIDDEN_ANY`) pass the test too: what the paths call is its rest entry on its environment,
//! `{ entry code, its env }`.

use velt_sema::hir::{self, TyId, TyKind};

use super::super::atomic::is_atomic;
use super::super::operand::proj;
use super::super::{cint, FnLower};
use super::fn_wrappers::{ENTRY, KIND, KIND_HIDDEN, KIND_HIDDEN_WRAP, KIND_REST, WRAPPED};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Is `cond` an `IsRestWrapper` test in a program where no value is a rest wrapper? Its `if`
    /// is its other branch alone. So it is where the function made, of type `ty`, takes a
    /// lock or an `Atomic` in this instance of generic code: sema refuses a rest wrapper there (its `fn_hiding`).
    pub(in crate::lower) fn no_rest_wrappers(&mut self, cond: &hir::Expr, ty: TyId) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::IsRestWrapper),
            ..
        } = &cond.kind
        else {
            return false;
        };
        self.cx.note_rest_unwrap();
        if !self.cx.boxing.rest_wrappers.get() {
            return true;
        }
        let ty = self.sub(ty);
        let TyKind::FnPtr { params, .. } = self.cx.kind(ty) else {
            return false;
        };
        let atomic =
            |cx: &Self, p: TyId| matches!(cx.cx.kind(p), TyKind::Adt(d, _) if is_atomic(cx.cx, d));
        (params.into_iter()).any(|p| self.cx.holds_mutex(p, 0, false) || atomic(self, p))
    }

    /// In the apply slot of a function value at `fp` of type `ty` held as `any`: when the value
    /// is a rest wrapper, its rest function (a closure with a rest entry, the entry) called with
    /// every argument (the slot returns there); code after this runs for any other value.
    /// `field`: `fp` is a field, which the function may replace while it runs, so the entry runs
    /// on a share of what it calls (`any_apply_value`).
    pub(in crate::lower) fn any_apply_rest(
        &mut self,
        fp: &Place,
        ty: TyId,
        field: bool,
        (argv, argc): (crate::vir::Local, crate::vir::Local),
        out: &Place,
    ) {
        let TyKind::FnPtr {
            ret,
            throws,
            rest: false,
            ..
        } = self.cx.kind(ty)
        else {
            return;
        };
        let Some(unknown) = self.cx.hir.unknown() else {
            return;
        };
        self.cx.note_rest_unwrap();
        if !self.cx.boxing.rest_wrappers.get() {
            return;
        }
        let elem = self.cx.intern(TyKind::Dyn(unknown, vec![]));
        let array = self.cx.intern(TyKind::Array(elem));
        let o_ty = self.cx.intern(TyKind::FnPtr {
            params: vec![array],
            ret,
            // With one error type for all, what values of the rest type throw (can_throw/), which
            // the entries go by too: not what values of `ty` do.
            throws: self.cx.hir.types().one_error.unwrap_or(throws),
            rest: true,
        });
        let o_ty = self.cx.canon(o_ty);
        let is = self.rest_wrapper_test(fp);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let inner = self.wrapped_place(fp);
        self.any_apply_value(&inner, o_ty, field, argv, argc, out);
        self.switch_to(no);
    }

    /// The rest function of the rest wrapper at `fp`, the value in its environment, or of the
    /// closure with a rest entry there, the entry on its environment (module docs), borrowed. The
    /// environment keeps the wrapper bit: `===` of a wrapper of the entry leads to the function
    /// the closure stands for, as `===` of the closure does.
    fn wrapped_place(&mut self, fp: &Place) -> Place {
        let env = Operand::Copy(proj(fp, Proj::Field(1)));
        let bare = self.untag_env(env.clone());
        let wa = self.cx.wrapper_env_agg();
        let ep = self.operand_place(bare, Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(wa)));
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        let held = Operand::Copy(proj(&base, Proj::Field(WRAPPED)));
        self.assign(out.clone(), Rvalue::Use(held));
        let kind = Operand::Copy(proj(&base, Proj::Field(KIND)));
        let hidden = cint(KIND_HIDDEN, Ty::Ptr);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind.clone(), hidden));
        let (entry, other, wrap, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.branch(is, entry, other);
        self.switch_to(entry);
        self.assign(proj(&out, Proj::Field(1)), Rvalue::Use(env.clone()));
        self.goto(done);
        // A hidden wrapper: its entry, after the wrapped value.
        self.switch_to(other);
        let is = self.kind_from(kind, KIND_HIDDEN_WRAP);
        self.branch(is, wrap, done);
        self.switch_to(wrap);
        let hw = self.cx.hidden_wrapper_env_agg();
        let code = proj(
            &proj(&proj(&ep, Proj::Deref(Ty::Agg(hw))), Proj::Field(ENTRY)),
            Proj::Field(0),
        );
        self.assign(proj(&out, Proj::Field(0)), Rvalue::Use(Operand::Copy(code)));
        self.assign(proj(&out, Proj::Field(1)), Rvalue::Use(env));
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// `IsRestWrapper(f)`: whether the function value `f` (borrowed) has the wrapper bit and a
    /// header of a kind from `KIND_REST` on (`rest_wrapper_test`).
    pub(in crate::lower) fn is_rest_wrapper(&mut self, f: &hir::Expr) -> Operand {
        self.cx.note_rest_unwrap();
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        if !self.cx.boxing.rest_wrappers.get() {
            let _ = self.expr(f);
            return no;
        }
        let place = self.place_expr(f);
        if self.dead() {
            return no;
        }
        self.rest_wrapper_test(&place)
    }

    /// Whether the function value at `fp` has the wrapper bit and a header of kind `KIND_REST`,
    /// `KIND_HIDDEN`, `KIND_HIDDEN_WRAP` or `KIND_HIDDEN_ANY`.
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
        let is = self.kind_from(kind, KIND_REST);
        self.assign(out.clone(), Rvalue::Use(is));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Is the wrapper kind `kind` one from `first` on?
    fn kind_from(&mut self, kind: Operand, first: i128) -> Operand {
        let k = self.cast_to(kind, Ty::Ptr, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, k, cint(first, Ty::U64)))
    }

    /// `RestOf(f)`: the function value the rest wrapper `f` (borrowed) wraps, shared, of type
    /// `ty`. Reached only where `IsRestWrapper(f)` is true.
    pub(in crate::lower) fn rest_of(&mut self, f: &hir::Expr, ty: TyId) -> Operand {
        let place = self.place_expr(f);
        let ca = self.cx.closure_agg();
        if self.dead() || !self.cx.boxing.rest_wrappers.get() {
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
