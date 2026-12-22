//! An intersection of object types: one object type with the fields of all.

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The object type with the fields of both `a` and `b` (`super`'s docs).
    pub(super) fn merge_objects(
        &mut self,
        a: TyId,
        b: TyId,
        module: usize,
        depth: u32,
    ) -> Result<TyId, String> {
        let (fa, fb) = (self.public_fields(a), self.public_fields(b));
        let mut out = fa;
        for f in fb {
            let Some(i) = out.iter().position(|g| g.name == f.name) else {
                out.push(f);
                continue;
            };
            let g = out[i].clone();
            let ty = match self.meet(g.ty, f.ty, module, depth + 1) {
                Ok(ty) => ty,
                Err(_) => {
                    let (ga, fb) = (self.display(g.ty), self.display(f.ty));
                    return Err(format!(
                        "field `{}` is `{ga}` in one part and `{fb}` in another",
                        f.name
                    ));
                }
            };
            out[i] = ShapeField {
                name: g.name,
                ty,
                readonly: g.readonly && f.readonly,
                optional: g.optional && f.optional,
            };
        }
        Ok(self.anon_type_with(&out, module))
    }

    /// The fields of object type `t`, its type arguments substituted.
    pub(crate) fn public_fields(&mut self, t: TyId) -> Vec<ShapeField> {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return vec![];
        };
        let Ok(fields) = self.fields_now(d) else {
            return vec![];
        };
        fields
            .into_iter()
            .filter(|(_, public)| *public)
            .map(|(f, _)| ShapeField {
                ty: self.subst(f.ty, &args),
                ..f
            })
            .collect()
    }
}
