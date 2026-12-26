//! A write through a view that the object's own field may not hold (velt_sema
//! view_refusal/tested.rs): its `TypeError` names the field and its two types.

use velt_sema::hir::{TyId, TyKind};

use super::any_fits::Fits;
use super::any_set::ST_REFUSED;
use super::{Cx, FnLower};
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
        self.refuse_saying(v, &text);
        self.switch_to(fits);
    }

    /// The same for a field no write through `any` reaches (`readonly`: it is declared so, of a
    /// class): refused whatever the value. False where no view lets the program write it.
    pub(super) fn refuse_readonly(
        &mut self,
        v: vir::Local,
        ty: TyId,
        (name, readonly): (&str, bool),
    ) -> bool {
        if !readonly || !self.cx.write_refusals() || self.cx.tested_for(ty, name).is_empty() {
            return false;
        }
        let class = self.any_target_name(ty);
        self.refuse_saying(
            v,
            &format!(
                "Cannot write '{name}': `{class}` declares it `readonly`. \
                 Declare it without `readonly`, or make a new object"
            ),
        );
        true
    }

    /// Answers a write that is refused: `*v` becomes the message, for the write site to throw.
    fn refuse_saying(&mut self, v: vir::Local, text: &str) {
        let vp = self.any_out(v);
        let (any, str_) = (self.cx.any_ty(), self.cx.str_ty());
        self.drop_glue(vp.clone(), any);
        let text = self.str_lit(text);
        self.any_box_into(text, str_, &vp);
        self.ret_status(ST_REFUSED);
    }

    /// The first type a write to field `name` of an object of type `ty` is tested for, and its type
    /// of the field.
    fn tested_field(&mut self, ty: TyId, name: &str) -> Option<(TyId, TyId)> {
        (self.cx.tested_for(ty, name).into_iter()).find_map(|on| {
            let (d, _) = self.plain_adt(on)?;
            let i = (self.cx.adt_def(d).fields.iter()).position(|f| f.name == name)?;
            let field = self.cx.member_ty(on, i as u32);
            // A tag takes what the object's field does (live_tags.rs).
            (!self.of_literals(field)).then_some((on, field))
        })
    }

    /// Is `t` a literal type, or a union of them?
    pub(super) fn of_literals(&mut self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Literal(_) => true,
            TyKind::Option(x, _) => self.of_literals(x),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).all(|v| match self.cx.variant_tys(t, v)[..] {
                    [x] => self.of_literals(x),
                    _ => false,
                })
            }
            _ => false,
        }
    }
}

impl Cx<'_> {
    /// The types a write to field `name` of an object of type `ty` is tested for, in order.
    pub(super) fn tested_for(&mut self, ty: TyId, name: &str) -> Vec<TyId> {
        let tested = self.hir.object_views().tested();
        if tested.is_empty() {
            return vec![];
        }
        super::record::answer("tested_for", (ty, name), |o| {
            let ty = self.canon(ty);
            (tested.all(o).iter())
                .filter(|(s, _, f)| f == name && self.canon(*s) == ty)
                .map(|t| t.1)
                .collect()
        })
    }
}
