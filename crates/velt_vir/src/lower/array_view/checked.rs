//! A new view whose every element is converted at once, where a `catch` takes a conversion's error
//! (any_errors.rs `checks_views`).

use velt_sema::hir::TyId;

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `f`, the check of the new view at `view`, which is dropped where a trap the check runs throws.
    pub(in crate::lower) fn held_while<R>(
        &mut self,
        view: Place,
        ty: TyId,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.push_scope(crate::lower::ScopeKind::Block);
        self.own_place(view, ty);
        let r = f(self);
        self.scopes.pop();
        r
    }

    /// After the view `v` (a box of the view type `ty`, which took the `any` at `p`) is made by
    /// a conversion whose `TypeError` a `catch` takes (any_errors.rs `cast_error_caught`): its
    /// elements converted now (`arrayViewCheck`), and the first that is not an element its
    /// conversion's `TypeError` (#5294). Converted when a read reached it, an element's
    /// `TypeError` came from std's view code, which stops the program, past that `catch`.
    pub(in crate::lower) fn array_view_checked(&mut self, v: &Operand, p: &Place, ty: TyId) {
        let e = self.elem_ty(ty);
        let payload = self.cx.payload_ty(ty);
        let pp = self.operand_place(v.clone(), Ty::Ptr);
        let (_, obj) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let vp = self.operand_place(v.clone(), Ty::Ptr);
        let msg = self.held_while(vp.clone(), ty, |lw| {
            hooks::array_view_check(lw, [e], ty::ArrayView::arg(obj))
                .emit(lw)
                .place()
        });
        let tag = self.any_tag_of(Operand::Copy(proj(&msg, Proj::Field(1))));
        let undef = cint(crate::lower::any::TAG_UNDEFINED as i128, Ty::U64);
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (fine, failed) = (self.new_block(), self.new_block());
        self.branch(ok, fine, failed);
        self.switch_to(failed);
        // The view holds the `any` it took: it goes with the view, not as the conversion's.
        let held = (self.cast_fail.drop).take_if(|(q, _)| q == p);
        self.drop_glue(vp, ty);
        self.cast_failed_with(msg.clone());
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        self.switch_to(fine);
        // An `undefined` given back as `any` may still hold a block of its own.
        let any = self.cx.any_ty();
        self.drop_glue(msg, any);
    }
}
