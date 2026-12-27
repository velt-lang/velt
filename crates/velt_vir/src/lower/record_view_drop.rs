//! The end of a record view (record_view.rs): its drop, and its change into the plain record of
//! its mirror before it goes to another thread. Each removes the view's entry from std's table of
//! views and releases its source.

use velt_sema::hir::TyId;

use super::record_view::VIEW_FIELD;
use super::{cint, FnLower};
use crate::vir::{Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Before the record of the view type `ty` at `r` goes to another thread (moved: its only
    /// reference): a view becomes a plain record of its mirror, brought up to date first; its
    /// entry leaves the table of views, its source is released and field 4 is 0. As in Node,
    /// where what a worker gets is a structured clone. (A shared one is copied: clone glue.)
    pub(super) fn record_view_detach(&mut self, r: &Place, ty: TyId) {
        // A shaped record arrives as a plain one too (record_shaped.rs).
        self.record_unshape(r, ty);
        if !self.cx.record_view(ty) {
            return;
        }
        let Some(sty) = self.cx.view_source_ty() else {
            return;
        };
        let me = Operand::Copy(r.clone());
        let at = r.clone();
        self.when_view(r, ty, |lw, src, mirror| {
            lw.view_resync(src.clone(), mirror, ty);
            let sp = lw.record_place(src);
            let target = lw.field_place(&sp, sty, 0);
            let key = lw.record_view_key(&target, false);
            let tyn = lw.record_view_tyn(ty);
            lw.record_view_remove(key, tyn, me);
            lw.drop_glue(sp, sty);
            let slot = lw.field_place(&at, ty, VIEW_FIELD);
            lw.assign(slot, Rvalue::Use(cint(0, Ty::U64)));
        });
    }

    /// The drop of the record of the view type `ty` at `r` (its object, about to be freed): for
    /// a view, its entry leaves the table of views and its source is released.
    pub(super) fn record_view_drop(&mut self, r: &Place, ty: TyId) {
        if !self.cx.record_view(ty) {
            return;
        }
        let Some(sty) = self.cx.view_source_ty() else {
            return;
        };
        let me = Operand::Copy(r.clone());
        self.when_view(r, ty, |lw, src, _| {
            let sp = lw.record_place(src);
            let target = lw.field_place(&sp, sty, 0);
            let key = lw.record_view_key(&target, false);
            let tyn = lw.record_view_tyn(ty);
            lw.record_view_remove(key, tyn, me);
            lw.drop_glue(sp, sty);
        });
    }
}
