//! `Intrinsic::IsObject`: is a value whose type is a type parameter an object or a function, as `typeof` and
//! `null` tell? A constant where the type at an instantiation tells. A nullable is what its payload is, a
//! union what the member it holds is, and an `any` what its descriptor says.

use velt_sema::hir::{self, TyId, TyKind};

use super::super::any::TAG_FUNCTION;
use super::super::operand::proj;
use super::super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, UnOp};

impl FnLower<'_, '_> {
    /// `IsObject(a)`: a `Bool` operand.
    pub(in crate::lower) fn object_test(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let p = self.place_of(v, t);
        let out = Place::local(self.temp(Ty::Bool));
        self.holds_object_into(&out, &p, t);
        Operand::Copy(out)
    }

    /// Assigns whether the value at `p` (of the concrete type `t`) is one to `out`.
    fn holds_object_into(&mut self, out: &Place, p: &Place, t: TyId) {
        let known = |b| Operand::Const(Const::Bool(b), Ty::Bool);
        let v = match self.cx.kind(t) {
            _ if self.cx.is_dynamic(t) => {
                let desc = Operand::Copy(proj(p, Proj::Field(1)));
                let tag = self.any_tag_of(desc.clone());
                let function = cint(TAG_FUNCTION as i128, Ty::U64);
                let object = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, tag, function));
                // A bigint is an object of velt/math's class.
                match self.desc_is_bigint(desc) {
                    Some(big) => self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, object, big)),
                    None => object,
                }
            }
            // An object that is viewed as a `T` may turn out to be nothing (truthy.rs).
            _ if self.view_ptr(p, t).is_some() => match self.view_ptr(p, t) {
                Some(v) => {
                    let nothing = self.view_nothing(v, true);
                    self.rvalue_temp(Ty::Bool, Rvalue::Unary(UnOp::Not, nothing))
                }
                None => known(true),
            },
            TyKind::Option(e, _) => {
                let (some, none, done) = (self.new_block(), self.new_block(), self.new_block());
                let is_some = self.option_is_some(p, t);
                self.branch(is_some, some, none);
                self.switch_to(none);
                self.assign(out.clone(), Rvalue::Use(known(false)));
                self.goto(done);
                self.switch_to(some);
                let payload = self.some_payload(p, t);
                self.holds_object_into(out, &payload, e);
                self.goto(done);
                return self.switch_to(done);
            }
            TyKind::Adt(..) if self.cx.is_union(t) => {
                let after = self.when_undefined(p, t, |lw| {
                    lw.assign(out.clone(), Rvalue::Use(known(false)));
                });
                self.assign(out.clone(), Rvalue::Use(known(false)));
                self.for_each_variant(p, t, |lw, _, parts| {
                    if let [(member, of)] = parts.as_slice() {
                        lw.holds_object_into(out, member, *of);
                    }
                });
                return self.unset_join(after);
            }
            TyKind::Adt(..) if self.is_bigint(t) => known(false),
            TyKind::Adt(d, _) if self.is_enum(t) && self.cx.is_c_like_enum(d) => known(false),
            _ => known(self.cx.any_tag(t) >= TAG_FUNCTION),
        };
        self.assign(out.clone(), Rvalue::Use(v));
    }
}
