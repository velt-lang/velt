//! A call through `any` of a member whose field may hold a function or not (`o.f(x)` with
//! `f?: (n: number) => number`, `f: F | null`, `f: string | F`): the value the field holds is
//! boxed as reading it through `any` boxes it (any_glue.rs `any_get_body`), and called through
//! its own apply slot, which answers `ST_NOT_FN` for `null`, `undefined` and what else is no
//! function.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::any_member::{SLOT_APPLY, ST_NOT_FN};
use super::FnLower;
use crate::vir::{self, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// May a field of type `t`, not a function type itself, hold a function that a call of the
    /// field through `any` reaches (module docs)?
    pub(super) fn may_hold_fn(&mut self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::FnPtr { .. } => true,
            TyKind::Option(inner, _) => self.may_hold_fn(inner),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).any(|v| match self.cx.variant_tys(t, v)[..] {
                    [m] => matches!(self.cx.kind(m), TyKind::FnPtr { .. }),
                    _ => false,
                })
            }
            _ => self.cx.is_dynamic(t),
        }
    }

    /// Call what field `i` (of type `fty`) of the object at `vp` of type `ty`, a `d`, holds with
    /// the arguments `argv`, `argc` (module docs), and return the status.
    pub(super) fn any_call_held(
        &mut self,
        vp: &Place,
        (ty, d, i): (TyId, DefId, usize),
        fty: TyId,
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
    ) {
        let fp = self.field_place(vp, ty, i as u32);
        // Left out, `f?: T` is `undefined`.
        let optional = self.cx.adt_def(d).fields[i].optional;
        self.when_unset(&fp, ty, i as u32, |lw| {
            lw.any_drop_args(argv, 0, argc);
            lw.ret_status(ST_NOT_FN);
        });
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        // A share: the call may replace the field.
        let v = self.share_value(Operand::Copy(fp), fty);
        let held = Place::local(self.temp(vt));
        match self.cx.any_boxable(fty) {
            true => self.any_box_with(v, fty, &held, optional),
            false => self.any_into(v, fty, any, &held),
        }
        let (data, desc) = self.any_parts(Operand::Copy(held.clone()), any);
        let mut args = vec![data];
        let n = self.awaited_count(argc, true);
        args.extend([argv, n, out].map(|l| Operand::Copy(Place::local(l))));
        let params = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(desc, SLOT_APPLY, args, params);
        let st = self.rvalue_temp(Ty::U8, Rvalue::Use(st));
        self.drop_glue(held, any);
        self.terminate(Terminator::Return(st));
    }
}
