//! `Intrinsic::AnyToExact`: the function (or struct) an `any` holds when it is of exactly the type
//! asked for (sema converts an `any` to a function type to it, and to a closure calling it
//! through `any` otherwise), so a round trip through `any` keeps the one function.

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `AnyIsList(a)`: `a`'s table is that of `any[]`.
    pub(super) fn any_is_list(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        if self.dead() {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        let (_, desc) = self.any_parts(v, t);
        let any = self.cx.any_ty();
        let list = self.cx.intern(TyKind::Array(any));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let want = self.vtable_addr(VtableKey::Impl(imp, list));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want))
    }

    /// `AnyRecordSymbols(a, like)`: field 2 (`symbols`, std/prelude/record.velt) of the record `a`
    /// holds is set. The fields of a record are references, a flag and a word whatever its values'
    /// type is, so the field is where the type of `like`, a record of some values, has it.
    pub(super) fn any_record_symbols(&mut self, a: &hir::Expr, like: &hir::Expr) -> Operand {
        const SYMBOLS_FIELD: u32 = 2;
        let (t, rec) = (self.sub(a.ty), self.sub(like.ty));
        let v = self.expr(a);
        if self.dead() {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        let (data, _) = self.any_parts(v, t);
        let data = self.copy_to_temp(data, Ty::Ptr);
        let r = self.any_value_place(data, rec);
        let table = self.field_place(&r, rec, SYMBOLS_FIELD);
        let opt = self.cx.adt_field_tys(rec)[SYMBOLS_FIELD as usize];
        self.option_is_some(&table, opt)
    }

    /// `AnyProxyTarget(a)`: the target of the `Proxy` `a` holds (`Proxy[PROXY_TARGET]()`, owned),
    /// else `a` itself, shared; `a` shared in a program without `Proxy`.
    pub(super) fn any_proxy_target(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let vt = self.cx.ty(t);
        if self.dead() {
            return self.zero_value(vt);
        }
        let out = Place::local(self.temp(vt));
        let proxy = self.cx.prelude_proxy_ty();
        let Some(proxy) = proxy else {
            let s = self.share_value(v, t);
            self.assign(out.clone(), Rvalue::Use(s));
            return Operand::Copy(out);
        };
        let (data, desc) = self.any_parts(v.clone(), t);
        let is = self.desc_is_proxy(desc, proxy);
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let d = self.temp(Ty::Ptr);
        self.assign(Place::local(d), Rvalue::Use(data));
        let target = velt_common::std_key!(proxy_target);
        if self.proxy_invoke(target, d, proxy, vec![], &out) {
            self.goto(done);
        } else {
            // A program whose `Proxy` has no target method compiled holds no proxy here.
            self.goto(no);
        }
        self.switch_to(no);
        let s = self.share_value(v, t);
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// `AnyZeroSign(a)`: `1` when `a` holds a `0`, `-1` for a `-0`, `0` for anything else. A
    /// `number` (`f64`) is read in place after one compare of the descriptor and tested by its
    /// bits (a `0` has none set, a `-0` only the sign bit), so a zero's sign is two compares;
    /// another number type (an `f32`, an `i32`, tag `number`) goes through its descriptor's
    /// number slot.
    pub(super) fn any_zero_sign(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        if self.dead() {
            return cint(0, Ty::I32);
        }
        let (data, desc) = self.any_parts(v, t);
        let out = Place::local(self.temp(Ty::I32));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::I32)));
        let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let want = self.vtable_addr(VtableKey::Impl(imp, f64_));
        let is_f64 = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
        let (num, other, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_f64, num, other);
        self.switch_to(num);
        let d = self.copy_to_temp(data.clone(), Ty::Ptr);
        let vp = self.any_value_place(d, f64_);
        self.zero_sign_into(Operand::Copy(vp), &out, done);
        self.switch_to(other);
        let tag = self.any_tag_of(desc.clone());
        let numt = cint(super::any::TAG_NUMBER as i128, Ty::U64);
        let is_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, numt));
        let slow = self.new_block();
        self.branch(is_num, slow, done);
        self.switch_to(slow);
        let x = self.any_slot_call(desc, super::any::SLOT_NUMBER, vec![data], Ty::F64);
        self.zero_sign_into(x, &out, done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// `keyOf` of the owned `any` at `p` (type `ty`, `same.rs` `key_of`): a `number` (`f64`)
    /// zero is replaced by a new `any` holding `+0`, after one compare of the descriptor and one
    /// of the value (`-0 == 0`). Its box may be shared with another `any` (`shared_dyn_box`),
    /// so it is dropped rather than written. An `object` or `Function` holds no number.
    pub(super) fn any_key_of(&mut self, p: &Place, ty: TyId) {
        if self.cx.is_narrow_dynamic(ty) {
            return;
        }
        let (data, desc) = (
            Operand::Copy(proj(p, Proj::Field(0))),
            Operand::Copy(proj(p, Proj::Field(1))),
        );
        let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let want = self.vtable_addr(VtableKey::Impl(imp, f64_));
        let is_f64 = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want.clone()));
        let (num, zero, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_f64, num, done);
        self.switch_to(num);
        let d = self.copy_to_temp(data, Ty::Ptr);
        let vp = self.any_value_place(d, f64_);
        let z = Operand::Const(Const::Float(0.0), Ty::F64);
        let is_zero = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(vp), z.clone()),
        );
        self.branch(is_zero, zero, done);
        self.switch_to(zero);
        // Written into `p`'s two words, as `value_to_dyn` builds an `f64`'s `any`: an aggregate
        // temporary would be registered for a drop on every path, this one included.
        self.drop_glue(p.clone(), ty);
        let b = self.dyn_box_alloc(f64_);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        self.store(proj(&bp, Proj::Deref(Ty::F64)), z);
        self.assign(proj(p, Proj::Field(0)), Rvalue::Use(b));
        self.assign(proj(p, Proj::Field(1)), Rvalue::Use(want));
        self.goto(done);
        self.switch_to(done);
    }

    /// `out` = the zero sign of the `f64` `x` (`1`, `-1` or left `0`), on to `done`. The bits
    /// without the sign bit are tested first, so one compare rules out every number but a zero;
    /// a second then tells `0` (no bit set) from `-0` (the sign bit).
    fn zero_sign_into(&mut self, x: Operand, out: &Place, done: crate::vir::BlockId) {
        let bits = self.float_bits(x, Ty::F64);
        let bits = Place::local(self.copy_to_temp(bits, Ty::U64));
        let magnitude = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Shl, Operand::Copy(bits.clone()), cint(1, Ty::U64)),
        );
        let zero = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, magnitude, cint(0, Ty::U64)),
        );
        let is_zero = self.new_block();
        self.branch(zero, is_zero, done);
        self.switch_to(is_zero);
        let pos = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(bits), cint(0, Ty::U64)),
        );
        let (p, n) = (self.new_block(), self.new_block());
        self.branch(pos, p, n);
        self.switch_to(p);
        self.assign(out.clone(), Rvalue::Use(cint(1, Ty::I32)));
        self.goto(done);
        self.switch_to(n);
        self.assign(out.clone(), Rvalue::Use(cint(-1, Ty::I32)));
        self.goto(done);
    }

    /// `AnyToExact(a)` of type `ty` (an option of a function or struct type): a new reference to
    /// the function (a copy of the struct) `a` holds when its table is that type's, else the
    /// nothing.
    pub(super) fn any_to_exact(&mut self, a: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let TyKind::Option(f, _) = self.cx.kind(ty) else {
            super::ice("AnyToExact of a type that is no option");
        };
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let vt = self.cx.ty(ty);
        if self.dead() {
            return self.zero_value(vt);
        }
        let (data, desc) = self.any_parts(v, t);
        let out = Place::local(self.temp(vt));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let want = self.vtable_addr(VtableKey::Impl(imp, f));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(same, yes, no);
        self.switch_to(yes);
        let fvt = self.cx.ty(f);
        let held = match self.cx.boxed(f) {
            true => data,
            false => {
                let dp = self.operand_place(data, Ty::Ptr);
                Operand::Copy(proj(&dp, Proj::Deref(fvt)))
            }
        };
        let s = self.share_value(held, f);
        // Moved straight into `out` (as `any_unbox` makes an option): a temporary registered
        // for a drop here would be dropped on the other path too, where it was never written.
        let some = match vt {
            Ty::Agg(agg) => self.rvalue_temp(
                vt,
                Rvalue::Aggregate(agg, vec![Operand::Const(Const::Bool(true), Ty::Bool), s]),
            ),
            _ => s,
        };
        self.assign(out.clone(), Rvalue::Use(some));
        self.goto(done);
        self.switch_to(no);
        let none = self.none_value(ty);
        self.assign(out.clone(), Rvalue::Use(none));
        self.goto(done);
        self.switch_to(done);
        self.own_value(Operand::Copy(out), ty)
    }
}
