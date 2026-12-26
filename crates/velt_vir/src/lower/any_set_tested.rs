//! A write through a view that the object's own field may not hold (velt_sema
//! view_refusal/tested.rs): its `TypeError` names the field and its two types.

use velt_sema::hir::TyId;

use super::any_fits::Fits;
use super::any_set::ST_REFUSED;
use super::FnLower;
use crate::vir;

impl FnLower<'_, '_> {
    /// Before the `any` at `*v` is written to field `name` (of type `fty`) of an object of type
    /// `ty`: one that a view's type lets the program write there and the field can't hold is refused
    /// (`ST_REFUSED`), `*v` the message for the write site to throw.
    pub(super) fn refuse_tested(&mut self, v: vir::Local, ty: TyId, (name, fty): (&str, TyId)) {
        let Some((on, field)) = self.tested_field(ty, name) else {
            return;
        };
        if !self.cx.write_refusals() {
            return;
        }
        let (on, field) = (self.any_target_name(on), self.any_target_name(field));
        let own = self.any_target_name(fty);
        let text = format!(
            "Cannot write '{name}': the object declares it as `{own}`, `{on}` as `{field}`. \
             Declare it alike, or write a value both take"
        );
        let vp = self.any_out(v);
        let fits = self.new_block();
        self.when_fits(&vp, fty, Fits::Field, fits);
        let (any, str_) = (self.cx.any_ty(), self.cx.str_ty());
        self.drop_glue(vp.clone(), any);
        let text = self.str_lit(&text);
        self.any_box_into(text, str_, &vp);
        self.ret_status(ST_REFUSED);
        self.switch_to(fits);
    }

    /// The first type a write to field `name` of an object of type `ty` is tested for, and its type of the field.
    fn tested_field(&mut self, ty: TyId, name: &str) -> Option<(TyId, TyId)> {
        let hir = self.cx.hir;
        let tested = &hir.object_views().tested;
        if tested.is_empty() {
            return None;
        }
        let ty = self.cx.canon(ty);
        let on = (tested.iter())
            .find(|(s, _, f)| f == name && self.cx.canon(*s) == ty)
            .map(|t| t.1)?;
        let (d, _) = self.plain_adt(on)?;
        let i = (self.cx.adt_def(d).fields.iter()).position(|f| f.name == name)?;
        Some((on, self.cx.member_ty(on, i as u32)))
    }
}
