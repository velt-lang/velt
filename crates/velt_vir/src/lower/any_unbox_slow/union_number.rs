//! In `AnyTo` a union with a number member (`string | number`) of an `any` holding a number of
//! another numeric type: that number converted to the member, as `AnyTo` of the number type
//! itself converts it (any_number.rs). An `any` holds a number literal member's value by its
//! own type (`2` in `(2 | string)[]` is an `i64`), so `(2 | string)[]` viewed as
//! `readonly (number | string)[]` reads its `2` this way (#5045).

use velt_sema::hir::{FloatTy, TyId, TyKind};

use crate::lower::glue::Glue;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, Callee, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` that holds none of its
    /// members: a number of another numeric type, converted to its `f64` member (else its
    /// first number member), into `out`, and on to `done`. Anything else goes on in the
    /// current block, with the `any` untouched.
    pub(in crate::lower) fn union_number(
        &mut self,
        p: &Place,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let numbers: Vec<(u32, TyId)> = (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] if matches!(self.cx.kind(pt), TyKind::Int(_) | TyKind::Float(_)) => {
                    Some((v, pt))
                }
                _ => None,
            })
            .collect();
        let f64_member = numbers
            .iter()
            .find(|(_, t)| matches!(self.cx.kind(*t), TyKind::Float(FloatTy::F64)));
        let Some(&(v, pt)) = f64_member.or(numbers.first()) else {
            return;
        };
        let vt = self.cx.ty(pt);
        let f = self.cx.late_glue(Glue::AnyNumeric, pt);
        let slot = Place::local(self.temp(vt));
        let args = vec![
            Operand::Copy(proj(p, Proj::Field(0))),
            Operand::Copy(proj(p, Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
        ];
        let ok = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(ok), yes, no);
        self.switch_to(yes);
        let view = self.cx.view(ty, v);
        let vp = proj(out, Proj::Cast(view));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(v as i128, Ty::U32)),
        );
        self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
        self.switch_to(no);
    }
}
