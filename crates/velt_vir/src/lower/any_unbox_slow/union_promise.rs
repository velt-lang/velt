//! In `AnyTo` a union with a promise member (`string | Promise<string>`) of an `any` holding a
//! promise of another type, if only for what it rejects with: that promise converted to the
//! member, as `AnyTo` of the promise type itself converts it (any_promise_cast.rs
//! `any_to_promise`, #5937).

use velt_sema::hir::{TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` (of type `from`) that holds
    /// none of its members: a promise, converted to the union's one promise member, into `out`,
    /// and on to `done`. Anything else goes on in the current block, with the `any` untouched.
    /// With several promise members nothing says which one a promise is.
    pub(in crate::lower) fn union_promise(
        &mut self,
        (p, from): (&Place, TyId),
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let promises: Vec<(u32, TyId)> = (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] if matches!(self.cx.kind(pt), TyKind::Promise(..)) => Some((v, pt)),
                _ => None,
            })
            .collect();
        let [(v, pt)] = promises[..] else {
            return;
        };
        let vt = self.cx.ty(pt);
        let val = Place::local(self.temp(vt));
        let (made, other) = (self.new_block(), self.new_block());
        self.any_to_promise(p, from, pt, &val, made);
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
