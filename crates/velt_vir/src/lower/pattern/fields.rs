//! What an object or an array pattern leaves of a value it owns (`drop_rest`), and the fields an object
//! pattern names more than once (`{ a, a: { b } }`): each of their names has a value of its own, so
//! none takes the field from the others and the field is dropped whole.

use velt_sema::hir::{Pat, TyId, TyKind};

use super::super::operand::proj;
use super::super::{cint, FnLower};
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

/// Does an object pattern with `fields` name field `i` more than once?
pub(super) fn named_again(fields: &[(u32, Pat)], i: u32) -> bool {
    fields.iter().filter(|(j, _)| *j == i).count() > 1
}

impl FnLower<'_, '_> {
    /// [`Self::drop_rest`] of an object pattern, or of a field moved out of a struct, class or
    /// tuple (`moved_field_pat`: a tuple's elements are its fields).
    pub(super) fn drop_rest_fields(&mut self, place: Place, ty: TyId, fields: &[(u32, Pat)]) {
        let tys = match self.cx.kind(ty) {
            TyKind::Tuple(tys) => tys,
            _ => self.cx.adt_field_tys(ty),
        };
        for (i, fty) in tys.into_iter().enumerate() {
            let fp = self.field_place(&place, ty, i as u32);
            match fields.iter().find(|(j, _)| *j as usize == i) {
                // Named more than once: its names have values of their own (`bind_parts`), and
                // the field is whole.
                Some(_) if named_again(fields, i as u32) => self.drop_glue(fp, fty),
                Some((_, p)) => self.drop_rest(fp, fty, p),
                None => self.drop_glue(fp, fty),
            }
        }
        self.drop_extras(&place, ty);
        if self.cx.is_class(ty) {
            self.object_free(Operand::Copy(place), ty);
        }
    }

    pub(super) fn drop_rest_array(&mut self, place: Place, ty: TyId, elems: &[Pat]) {
        let elem = self.elem_ty(ty);
        for (i, p) in elems.iter().enumerate() {
            let ep = self.elem_place(&place, cint(i as i128, Ty::U64), elem);
            self.drop_rest(ep, elem, p);
        }
        if self.cx.needs_drop(elem) {
            let k = self.temp(Ty::U64);
            self.assign(
                Place::local(k),
                Rvalue::Use(cint(elems.len() as i128, Ty::U64)),
            );
            let len = Operand::Copy(proj(&place, Proj::Field(1)));
            self.count_loop(k, len, |lw, k| {
                let ep = lw.elem_place(&place, k, elem);
                lw.drop_glue(ep, elem);
            });
        }
        self.free_buffer(&place, elem);
    }
}
