//! In `AnyTo` a union with a function member (`string | ((n: number) => void)`) of an `any`
//! holding a function of another type, if only for what it throws: that function converted to
//! the member, as `AnyTo` of the function type itself converts it (any_generic_fn.rs
//! `any_to_fn_view`, #5444).

use velt_sema::hir::{TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` (descriptor `desc`) that
    /// holds none of its members: a function, converted to the union's one function member,
    /// into `out`, and on to `done`. Anything else goes on in the current block, with the `any`
    /// untouched. With several function members nothing says which one a function is.
    pub(in crate::lower) fn union_fn_view(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let fns: Vec<(u32, TyId)> = (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] if matches!(self.cx.kind(pt), TyKind::FnPtr { .. }) => Some((v, pt)),
                _ => None,
            })
            .collect();
        let [(v, pt)] = fns[..] else {
            return;
        };
        let vt = self.cx.ty(pt);
        let val = Place::local(self.temp(vt));
        let (made, other) = (self.new_block(), self.new_block());
        self.any_to_fn_view(p, pt, desc, &val, made);
        self.goto(other);
        self.switch_to(made);
        let vp = proj(out, Proj::Cast(self.cx.view(ty, v)));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(v as i128, Ty::U32)),
        );
        self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(val)));
        self.goto(done);
        self.switch_to(other);
    }
}
