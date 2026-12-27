//! In `AnyTo` a union with a number member (`string | number`) of an `any` holding a number of
//! another numeric type: that number converted to the member, as `AnyTo` of the number type
//! itself converts it (any_number.rs). An `any` holds a number literal member's value by its
//! own type (`2` in `(2 | string)[]` is an `i64`), so `(2 | string)[]` viewed as
//! `readonly (number | string)[]` reads its `2` this way (#5045).

use velt_sema::hir::{FloatTy, TyId, TyKind};

use crate::lower::any::TAG_NUMBER;
use crate::lower::glue::Glue;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The integer members of the union `ty` where it has no float member, which holds any number.
    pub(in crate::lower) fn union_integers(&mut self, ty: TyId) -> Vec<(u32, TyId)> {
        let n = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
            _ => 0,
        };
        let mut ints = vec![];
        for v in 0..n {
            if let [pt] = self.cx.variant_tys(ty, v)[..] {
                match self.cx.kind(pt) {
                    TyKind::Float(_) => return vec![],
                    TyKind::Int(_) => ints.push((v, pt)),
                    _ => {}
                }
            }
        }
        ints
    }

    /// A number the `any` at `p` holds as the first integer member of the union `ty` that holds
    /// it, where a write or an argument keeps the number or stops, and a lookup's key misses
    /// (any_number.rs `any_number_convert`), into `out`, and on to `done`. Any other value goes
    /// on in the current block.
    pub(in crate::lower) fn union_number_exact(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: vir::BlockId,
    ) {
        let mut ints = self.union_integers(ty);
        let Some((v, pt)) = ints.pop() else {
            return;
        };
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc.clone());
        let num = cint(TAG_NUMBER as i128, Ty::U64);
        let is_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, num));
        let (yes, kept, no) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_num, yes, no);
        self.switch_to(yes);
        for m in ints {
            self.union_number_try(p, ty, m, Glue::AnyNumericFits, out, done);
        }
        let vt = self.cx.ty(pt);
        let slot = Place::local(self.temp(vt));
        self.any_write = true;
        let outer = self.cast_fail.drop.replace((p.clone(), from));
        let site = self.cast_fail.site.replace((self.scopes.len(), None, None));
        let stops = self.any_number_convert(p, pt, desc, &slot, kept);
        self.any_write = false;
        // Here is a lookup's key that no member holds; a write's number has left with its error.
        if !stops && !self.cast_missed() {
            self.terminate(vir::Terminator::Unreachable);
        }
        self.cast_fail.drop = outer;
        self.cast_fail.site = site;
        self.switch_to(kept);
        self.union_member_into(ty, v, slot, out);
        self.goto(done);
        self.switch_to(no);
    }

    /// The number at `slot` as the member `v` of the union `ty`, into `out`.
    pub(in crate::lower) fn union_member_into(
        &mut self,
        ty: TyId,
        v: u32,
        slot: Place,
        out: &Place,
    ) {
        let view = self.cx.view(ty, v);
        let vp = proj(out, Proj::Cast(view));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(v as i128, Ty::U32)),
        );
        self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(slot)));
    }

    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` that holds none of its
    /// members: a number of another numeric type, converted to its `f64` member (else an
    /// integer member that holds it, a float one, the first), into `out`, and on to `done`.
    /// Anything else goes on in the current block, with the `any` untouched.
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
        let is = |lw: &Self, t: TyId, k: fn(FloatTy) -> bool| match lw.cx.kind(t) {
            TyKind::Float(f) => k(f),
            _ => false,
        };
        let f64_member = numbers
            .iter()
            .find(|n| is(self, n.1, |f| f == FloatTy::F64));
        let float = f64_member.or_else(|| numbers.iter().find(|n| is(self, n.1, |_| true)));
        // The members tried, in order: `i32 | f32` holds `16777217` as the `i32`, exactly, and
        // `2.5` as the `f32`; `u8 | i64` holds `300` as the `i64`.
        let mut tries: Vec<(u32, TyId, Glue)> = vec![];
        if f64_member.is_none() && numbers.len() > 1 {
            let ints = numbers.iter().filter(|n| !is(self, n.1, |_| true));
            tries.extend(ints.map(|&(v, pt)| (v, pt, Glue::AnyNumericFits)));
        }
        let last = float.or(numbers.first());
        tries.extend(last.map(|&(v, pt)| (v, pt, Glue::AnyNumeric)));
        for (v, pt, glue) in tries {
            self.union_number_try(p, ty, (v, pt), glue, out, done);
        }
    }

    /// One member `v`, of the number type `pt`, tried by [`Self::union_number`] with `glue`,
    /// which answers `false`, the `any` kept, for what it doesn't convert.
    fn union_number_try(
        &mut self,
        p: &Place,
        ty: TyId,
        (v, pt): (u32, TyId),
        glue: Glue,
        out: &Place,
        done: vir::BlockId,
    ) {
        let vt = self.cx.ty(pt);
        let f = self.cx.late_glue(glue, pt);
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
        self.union_member_into(ty, v, slot, out);
        self.goto(done);
        self.switch_to(no);
    }
}
