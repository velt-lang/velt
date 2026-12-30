//! Methods of object literals made of a function that a write through `any` stores
//! (`hir::FnWrapped::Method`, velt_sema `dynamic_fn_views/method.rs`): closures that take the object
//! first and call the `any` they capture. In JavaScript the property holds the function written, so
//! what reads or calls it through `any` takes that one, out of the closure's environment
//! (`{ drop, clone, transfer, kind, the any }`, a function wrapper's without the wrapper bit).

use velt_sema::hir::{DefId, FnWrapped};

use super::super::operand::proj;
use super::super::{cfunc, cint, Cx, FnLower, Work};
use super::fn_wrappers::{KIND, WRAPPED};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The kind of such an environment. The drop entry says which closure's it is, but a link that
/// folds functions of the same code gives a method capturing an `any` and a number the same one:
/// no number a program has there.
const KIND_METHOD: i128 = 0x7d3a_91c6_e85b_f24d;

impl Cx<'_> {
    /// Is closure `def` a method of an object literal made of an `any` (module docs)?
    pub(super) fn is_made_method(&self, def: DefId) -> bool {
        matches!(self.hir.fn_wrappers().get(&def), Some(FnWrapped::Method(_)))
    }
}

impl FnLower<'_, '_> {
    /// The kind of such a closure's environment at `base`.
    pub(super) fn fill_method_header(&mut self, base: &Place) {
        let kind = Rvalue::Use(cint(KIND_METHOD, Ty::Ptr));
        self.assign(proj(base, Proj::Field(KIND)), kind);
    }

    /// Where the function value at `at` is a method that closure `def` made of an `any`
    /// (`hir::FnWrapped::Method`), `then` with that `any`'s place, which ends the block; else on.
    pub(in crate::lower) fn written_method(
        &mut self,
        at: &Place,
        def: DefId,
        then: impl FnOnce(&mut Self, Place),
    ) {
        let (env, _) = self.closure_env(at);
        let (some, made, yes, no) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let is = self.non_null(env.clone());
        self.branch(is, some, no);
        self.switch_to(some);
        let ea = self.cx.env_agg(def, &[]);
        let base = proj(&self.operand_place(env, Ty::Ptr), Proj::Deref(Ty::Agg(ea)));
        let word = |k| Rvalue::Use(Operand::Copy(proj(&base, Proj::Field(k))));
        let drop = self.rvalue_temp(Ty::Ptr, word(0));
        let want = cfunc(self.cx.func(Work::EnvDrop(def, vec![])));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, drop, want));
        self.branch(is, made, no);
        self.switch_to(made);
        let kind = self.rvalue_temp(Ty::Ptr, word(KIND));
        let want = cint(KIND_METHOD, Ty::Ptr);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, want));
        self.branch(is, yes, no);
        self.switch_to(yes);
        then(self, proj(&base, Proj::Field(WRAPPED)));
        self.switch_to(no);
    }
}
