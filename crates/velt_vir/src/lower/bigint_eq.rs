//! `===` and `typeof` of a type parameter that is velt/math's `BigInt` (the type `bigint`, #1088):
//! a bigint is a value in JavaScript, so `p === q` of a `T` (`Intrinsic::Same`) compares the
//! numbers, through the class's `compareTo` (its `Comparable<BigInt>` implementation), where
//! another class compares by identity; sema does the same where the type is known. `typeof` is
//! `"bigint"`, folded for a type parameter (param_any.rs) and asked of an `any` by its descriptor.

use velt_sema::hir::{self, TyId, TyKind};
use velt_sema::ANY_BIGINT;

use super::glue::VtableKey;
use super::{cint, ice, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// The qualified name of velt/math's `BigInt`.
const BIGINT: &str = velt_common::std_item!(math_bigint, "BigInt");

/// What a bigint's hash is made with where no map's secret is: 2^64 over the golden ratio, odd.
const KNOWN: u64 = 0x9e37_79b9_7f4a_7c15;

impl Cx<'_> {
    pub(super) fn is_bigint_type(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == BIGINT)
    }

    /// Records, when a pass ends, that the program can hold a bigint as `any`.
    pub(super) fn note_any_bigint(&mut self) {
        let held = self.facts.dyn_types.iter().any(|t| self.is_bigint_type(*t));
        if held {
            self.note_std_use(ANY_BIGINT);
        }
    }
}

impl FnLower<'_, '_> {
    /// Is the concrete type `t` velt/math's `BigInt`?
    pub(super) fn is_bigint(&self, t: TyId) -> bool {
        self.cx.is_bigint_type(t)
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
        let d = self.cx.class_loaded(BIGINT)?;
        let imp = hir.any_impl()?;
        let t = self.cx.intern(TyKind::Adt(d, vec![]));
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
    /// by value (`KeyEq` is [`Self::bigint_same`]'s): its `hashKey` by a number anybody knows, of its
    /// sign and every limb. (U64 operand.)
    pub(super) fn bigint_hash(&mut self, place: &Place, t: TyId) -> Operand {
        self.bigint_hash_by(place, t, cint(KNOWN as i128, Ty::U64))
    }

    /// The `hashKey` of the bigint at `place` by `secret`, a map's own or `KNOWN`.
    pub(super) fn bigint_hash_by(&mut self, place: &Place, t: TyId, secret: Operand) -> Operand {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            ice("the hash of a type that is not BigInt");
        };
        let hash_key = self.class_method(d, "hashKey");
        let it = Operand::Copy(place.clone());
        self.hash_unless_zero(it.clone(), cint(0, Ty::U64), |cx| {
            cx.call_def(hash_key, vec![], vec![it, secret], &[])
        })
    }

    /// `BigInt` where `ty` is `BigInt | null` (or `| undefined`).
    pub(super) fn nullable_bigint(&mut self, ty: TyId) -> Option<TyId> {
        match self.cx.kind(ty) {
            TyKind::Option(e, _) if self.is_bigint(e) => Some(e),
            _ => None,
        }
    }

    /// [`Self::bigint_same`] of two values of `ty`, `BigInt` (`e`) or nothing: the same nothing, or the
    /// same number (Bool operand).
    pub(super) fn nullable_bigint_same(
        &mut self,
        a: &Place,
        b: &Place,
        ty: TyId,
        e: TyId,
    ) -> Operand {
        let eq = self.identity(a, b, ty);
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(eq.clone()));
        let (apart, done) = (self.new_block(), self.new_block());
        self.branch(eq, done, apart);
        self.switch_to(apart);
        for p in [a, b] {
            let some = self.option_is_some(p, ty);
            self.when(some, done);
        }
        let [x, y] = [a, b].map(|p| self.some_payload(p, ty));
        if let Some(same) = self.bigint_same(&x, &y, e) {
            self.assign(out.clone(), Rvalue::Use(same));
        }
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The hash agreeing with [`Self::nullable_bigint_same`] (U64 operand).
    pub(super) fn nullable_bigint_hash(&mut self, place: &Place, ty: TyId, e: TyId) -> Operand {
        let out = Place::local(self.temp(Ty::U64));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U64)));
        let some = self.option_is_some(place, ty);
        let done = self.new_block();
        self.when(some, done);
        let payload = self.some_payload(place, ty);
        let h = self.bigint_hash(&payload, e);
        self.assign(out.clone(), Rvalue::Use(h));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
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

    /// The `Comparable` implementation for `t` and its `compareTo` slot. (`t` is the class
    /// `BigInt`, which has no type arguments: its type is one, as written and canonical.)
    fn compare_to_impl(&self, t: TyId) -> Option<(u32, u32)> {
        let hir = self.cx.hir;
        let o = crate::lower::record::never_kept("the `Comparable` of a type");
        hir.all_impls(o).iter().enumerate().find_map(|(k, imp)| {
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
