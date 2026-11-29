//! `===` and `typeof` of a type parameter that is velt/math's `BigInt` (the type `bigint`, #1088):
//! a bigint is a value in JavaScript, so `p === q` of a `T` (`Intrinsic::Same`) compares the
//! numbers, through the class's `compareTo` (its `Comparable<BigInt>` implementation), where
//! another class compares by identity; sema does the same where the type is known. `typeof` is
//! `"bigint"`, folded for a type parameter (param_any.rs) and asked of an `any` by its descriptor.

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::VtableKey;
use super::{cint, ice, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// The qualified name of velt/math's `BigInt`.
const BIGINT: &str = velt_common::std_item!(math_bigint, "BigInt");

impl FnLower<'_, '_> {
    /// Is the concrete type `t` velt/math's `BigInt`?
    pub(super) fn is_bigint(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return false;
        };
        matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.name == BIGINT)
    }

    /// In `typeof` of an `any` whose tag is an object's (any.rs): when the program has velt/math's
    /// `BigInt`, a branch that writes `"bigint"` to `out` and goes to `done` for a descriptor
    /// that is the class's (a bigint boxed from a union or through a type parameter).
    pub(super) fn bigint_typeof(&mut self, desc: Operand, out: &Place, done: vir::BlockId) {
        let hir = self.cx.hir;
        let Some(d) =
            (hir.defs.iter()).position(|d| matches!(d, hir::Def::Adt(a) if a.name == BIGINT))
        else {
            return;
        };
        let Some(imp) = hir.any_impl else {
            return;
        };
        let t = self.cx.intern(TyKind::Adt(hir::DefId(d as u32), vec![]));
        let bdesc = self.vtable_addr(VtableKey::Impl(imp, t));
        let is_b = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, bdesc));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_b, yes, no);
        self.switch_to(yes);
        let s = self.str_lit("bigint");
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(no);
    }

    /// `a === b` (`Intrinsic::Same`) of two bigints at two places: `a.compareTo(b) == 0`, where
    /// sema left the comparison to lowering (a type parameter that is `BigInt` in this instance).
    /// `None` without a `Comparable` implementation to call.
    pub(super) fn bigint_same(&mut self, a: &Place, b: &Place, t: TyId) -> Option<Operand> {
        let (index, slot) = self.compare_to_impl(t)?;
        let (def, targs) = self.cx.impl_method(index, t, slot);
        let args = vec![Operand::Copy(a.clone()), Operand::Copy(b.clone())];
        let c = self.call_def(def, targs, args, &[]);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, c, cint(0, Ty::I64))))
    }

    /// `AnySame` of two bigints (any.rs, data pointers `a`, `b`): a bigint is a value in
    /// JavaScript, so two compare by their numbers. `None` for another type.
    pub(super) fn any_bigint_same(
        &mut self,
        a: vir::Local,
        b: vir::Local,
        ty: TyId,
    ) -> Option<Operand> {
        if !self.is_bigint(ty) {
            return None;
        }
        self.bigint_same(&Place::local(a), &Place::local(b), ty)
    }

    /// The hash of the bigint at `place` as a `Map` or `Set` key, agreeing with comparing them
    /// by value (`KeyEq` is [`Self::bigint_same`]'s): the hash of its nearest number, which equal
    /// bigints share (U64 operand).
    pub(super) fn bigint_hash(&mut self, place: &Place, t: TyId) -> Operand {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            ice("bigint_hash of a type that is not BigInt");
        };
        let to_number = self.class_method(d, "toNumber");
        let x = self.call_def(to_number, vec![], vec![Operand::Copy(place.clone())], &[]);
        let bits = self.key_float_bits(x, Ty::F64);
        self.fx_combine(cint(0, Ty::U64), bits)
    }

    /// Is the bigint at `place` other than `0n` (truthiness, as in JavaScript)? (Bool operand.)
    pub(super) fn bigint_truthy(&mut self, place: &Place, t: TyId) -> Operand {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            ice("bigint_truthy of a type that is not BigInt");
        };
        let compare = self.class_method(d, "compareToInt");
        let args = vec![Operand::Copy(place.clone()), cint(0, Ty::I64)];
        let c = self.call_def(compare, vec![], args, &[]);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, c, cint(0, Ty::I64)))
    }

    /// The `Comparable` implementation for `t` and its `compareTo` slot.
    fn compare_to_impl(&self, t: TyId) -> Option<(u32, u32)> {
        let hir = self.cx.hir;
        hir.impls.iter().enumerate().find_map(|(k, imp)| {
            let hir::Def::Interface(i) = hir.def(imp.iface) else {
                return None;
            };
            if imp.ty != t || !i.name.ends_with("Comparable") {
                return None;
            }
            let slot = i.methods.iter().position(|m| m.name == "compareTo")?;
            Some((k as u32, slot as u32))
        })
    }
}
