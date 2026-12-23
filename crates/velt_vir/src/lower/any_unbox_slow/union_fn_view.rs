//! In `AnyTo` a union with a function member (`string | ((n: number) => void)`) of an `any`
//! holding a function of another type, if only for what it throws: that function converted to
//! the member, as `AnyTo` of the function type itself converts it (any_generic_fn.rs
//! `any_to_fn_view`, #5444). A generator of another error type goes to a generator member the
//! same way (velt_sema `dynamic_generator.rs`, #5864).

use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// In `AnyTo` the union `ty` (`n` variants) of the `any` at `p` (descriptor `desc`) that
    /// holds none of its members: a function, converted to the union's one function member (a
    /// generator, to its one member of that generator class), into `out`, and on to `done`.
    /// Anything else goes on in the current block, with the `any` untouched. With several such
    /// members nothing says which one it is.
    pub(in crate::lower) fn union_fn_view(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        // Each member of such a type, with its generator class (`None`: a function).
        let members: Vec<(u32, TyId, Option<DefId>)> = (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] => match self.cx.kind(pt) {
                    TyKind::FnPtr { .. } => Some((v, pt, None)),
                    TyKind::Adt(d, _) if self.cx.is_class(pt) && self.is_generator_class(d) => {
                        Some((v, pt, Some(d)))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for &(v, pt, class) in &members {
            if members.iter().filter(|m| m.2 == class).count() == 1 {
                self.union_member_view(p, desc.clone(), (ty, v, pt), out, done);
            }
        }
    }

    /// [`Self::union_fn_view`] for the member of type `pt`, variant `v` of the union `ty`.
    fn union_member_view(
        &mut self,
        p: &Place,
        desc: Operand,
        (ty, v, pt): (TyId, u32, TyId),
        out: &Place,
        done: vir::BlockId,
    ) {
        let vt = self.cx.ty(pt);
        let val = Place::local(self.temp(vt));
        let (made, other) = (self.new_block(), self.new_block());
        self.any_to_calm_generator(p, pt, &val, made);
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
