//! The array given to a function that only reads it, of an element type whose arrays may be views
//! (`Stabilize::IfView`): a plain one is lent as it is, and only a view is shared for the call.

use velt_sema::hir::{self, DefId, TyId};

use crate::lower::operand::proj;
use crate::lower::FnLower;
use crate::vir::{Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Is `def` quiet where the one array among `args`, of a view type, is no view (`Quiet::PlainArrays`),
    /// the others being plain values? Not where an argument after the array may replace what it is read
    /// from, before the callee runs, nor where one is lent in place: the trap of a view may free or move
    /// what it lies in, and a push of the callee the buffer.
    pub(in crate::lower) fn quiet_for_plain_array(
        &mut self,
        def: DefId,
        args: &[hir::Expr],
    ) -> bool {
        if self.cx.boxing.array_views.is_empty() {
            return false;
        }
        let mut array = None;
        for (i, a) in args.iter().enumerate() {
            let ty = self.sub(a.ty);
            if self.cx.array_view(ty) {
                if array.replace(i).is_some() {
                    return false;
                }
            } else if self.through_counted_value(ty) || self.lent_in_place(a, ty) {
                return false;
            }
        }
        let Some(i) = array else { return false };
        if !self
            .cx
            .quiet_as(def, crate::lower::quiet::Quiet::PlainArrays)
        {
            return false;
        }
        let later = self.later_each(args)[i];
        let own = crate::lower::sequence::root_local(&args[i]);
        !(later.memory || later.locals && later.only.is_none_or(|l| Some(l) == own))
    }

    /// Is `a`, a plain value of type `ty`, given to a callee by the address of the place it is in, which is
    /// no variable of this function that stays as it is?
    fn lent_in_place(&mut self, a: &hir::Expr, ty: TyId) -> bool {
        matches!(self.cx.ty(ty), Ty::Agg(_)) && !self.fixed_local(a)
    }

    /// Does a value of type `ty` hold anything a call could free?
    fn through_counted_value(&mut self, ty: TyId) -> bool {
        self.cx.needs_drop(ty) || self.cx.counted(ty)
    }

    /// The argument `a` of a call that runs no code but the traps of a view it is given
    /// ([`Self::quiet_for_plain_array`]): a view is shared for the call, as the trap may replace the place
    /// it is read from. A plain array, which has elements or no view's header, costs one test.
    pub(in crate::lower) fn borrow_if_plain(&mut self, a: &hir::Expr) -> Operand {
        let ty = self.sub(a.ty);
        let v = self.stable_borrow_as(a, &[], false);
        if !self.cx.array_view(ty)
            || !(self.through_counted(a, ty) || self.in_shared_cell(a))
            || !self.cx.counted(ty)
            || self.dead()
        {
            return v;
        }
        let arr = Place::local(self.copy_to_temp(v, Ty::Ptr));
        let shared = self.temp(Ty::Bool);
        let flag = |b| Rvalue::Use(Operand::Const(Const::Bool(b), Ty::Bool));
        self.assign(Place::local(shared), flag(false));
        let payload = self.cx.payload_ty(ty);
        let hdr = proj(&arr, Proj::Deref(payload));
        let join = self.new_block();
        self.view_asked(&hdr, join);
        let s = self.share_value(Operand::Copy(arr.clone()), ty);
        self.assign(arr.clone(), Rvalue::Use(s));
        self.assign(Place::local(shared), flag(true));
        self.goto(join);
        self.switch_to(join);
        self.own_flagged(arr.clone(), ty, shared);
        Operand::Copy(arr)
    }
}
