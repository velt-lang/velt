//! `===` and `typeof` of a type parameter that is velt/math's `BigInt` (the type `bigint`, #1088):
//! a bigint is a value in JavaScript, so `p === q` of a `T` (`Intrinsic::Same`) compares the
//! numbers, through the class's `compareTo` (its `Comparable<BigInt>` implementation), where
//! another class compares by identity; sema does the same where the type is known. `typeof` is
//! `"bigint"`, folded for a type parameter (param_any.rs) and asked of an `any` by its descriptor.

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::VtableKey;
use super::{cint, ice, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// The qualified name of velt/math's `BigInt`.
const BIGINT: &str = velt_common::std_item!(math_bigint, "BigInt");

/// The `stdUsed` name of "the program can hold a bigint as `any`": its `any` table is built
/// (`Cx::note_any_bigint`), which every way a bigint gets into an `any` does. Without it, the
/// `any` operators carry nothing for bigints (std/lang/hooks/any_ops.velt, #4233).
const ANY_BIGINT: &str = "anyBigint";

impl Cx<'_> {
    /// Records, when a pass ends, that the program can hold a bigint as `any`.
    pub(super) fn note_any_bigint(&mut self) {
        let held = (self.facts.dyn_types.iter()).any(|t| match self.types.kind(*t) {
            TyKind::Adt(d, _) => matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == BIGINT),
            _ => false,
        });
        if held {
            self.note_std_use(ANY_BIGINT);
        }
    }
}

impl FnLower<'_, '_> {
    /// Is the concrete type `t` velt/math's `BigInt`?
    pub(super) fn is_bigint(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return false;
        };
        matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.name == BIGINT)
    }

    /// In `typeof` of an `any` whose tag is an object's (any.rs): when the program holds bigints
    /// as `any`, a branch that writes `"bigint"` to `out` and goes to `done` for a descriptor
    /// that is the class's (a bigint boxed from a union or through a type parameter).
    pub(super) fn bigint_typeof(&mut self, desc: Operand, out: &Place, done: vir::BlockId) {
        let Some(is_b) = self.desc_is_bigint(desc) else {
            return;
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_b, yes, no);
        self.switch_to(yes);
        let s = self.str_lit("bigint");
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(no);
    }

    /// Is the `any` descriptor `desc` velt/math's `BigInt`'s? (Bool operand; `None` in a program
    /// that holds no bigint as `any`: asking must not build the table itself.)
    pub(super) fn desc_is_bigint(&mut self, desc: Operand) -> Option<Operand> {
        if !self.cx.std_used(ANY_BIGINT) {
            return None;
        }
        let hir = self.cx.hir;
        let d =
            (hir.defs.iter()).position(|d| matches!(d, hir::Def::Adt(a) if a.name == BIGINT))?;
        let imp = hir.any_impl?;
        let t = self.cx.intern(TyKind::Adt(hir::DefId(d as u32), vec![]));
        let bdesc = self.vtable_addr(VtableKey::Impl(imp, t));
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, bdesc)))
    }

    /// Is either of the `any` descriptors `a` and `b` `BigInt`'s? (Bool operand; `None` in a
    /// program that holds none, as [`Self::desc_is_bigint`].)
    pub(super) fn either_bigint(&mut self, a: &Operand, b: &Operand) -> Option<Operand> {
        let x = self.desc_is_bigint(a.clone())?;
        let y = self.desc_is_bigint(b.clone())?;
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, x, y)))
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
    /// by value (`KeyEq` is [`Self::bigint_same`]'s): its `hashKey()`, a hash of its sign and
    /// every limb, which tells apart any two bigints that differ. (U64 operand.)
    pub(super) fn bigint_hash(&mut self, place: &Place, t: TyId) -> Operand {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            ice("bigint_hash of a type that is not BigInt");
        };
        let hash_key = self.class_method(d, "hashKey");
        let x = self.call_def(hash_key, vec![], vec![Operand::Copy(place.clone())], &[]);
        // MurmurHash3's finalizer: `hashKey`'s xor-multiply only carries bits upward, so keys
        // that differ only in a limb's high bits would share their low bits (the bucket).
        let x = self.xor_shift(x, 33);
        let k = cint(0xff51afd7ed558ccd_u64 as i128, Ty::U64);
        let x = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, x, k));
        let x = self.xor_shift(x, 33);
        self.fx_combine(cint(0, Ty::U64), x)
    }

    /// `x ^ (x >>> n)` of the `u64` `x`.
    fn xor_shift(&mut self, x: Operand, n: i128) -> Operand {
        let x = self.copy_to_temp(x, Ty::U64);
        let (a, b) = (
            Operand::Copy(Place::local(x)),
            Operand::Copy(Place::local(x)),
        );
        let hi = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, a, cint(n, Ty::U64)));
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitXor, b, hi))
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
