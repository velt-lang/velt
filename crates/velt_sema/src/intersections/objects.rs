//! An intersection of object types: one object type with the fields of all.

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{Nothing, TyId, TyKind};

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
            // `{ x?: T } & { x: T | undefined }` is required and may hold `undefined`.
            let (gt, ft) = match g.optional == f.optional {
                true => (g.ty, f.ty),
                false => (self.read_ty(&g), self.read_ty(&f)),
            };
            let ty = match self.meet(gt, ft, module, depth + 1) {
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

    /// The type field `f` reads as: its declared type, with `undefined` for an optional one (a
    /// dynamic one holds it already), as `anon` makes the field.
    pub(crate) fn read_ty(&mut self, f: &ShapeField) -> TyId {
        match f.optional && self.dynamic(f.ty).is_none() {
            true => self.ty.option_of(f.ty, Nothing::Undefined),
            false => f.ty,
        }
    }

    /// What a type argument in the optional field `pattern` is inferred from, in the field `f`:
    /// its type without `undefined` (`S = string` for `{ x?: S }` from `{ x: string |
    /// undefined }`), as in TypeScript.
    pub(crate) fn inferred_from(&mut self, pattern: &ShapeField, f: &ShapeField) -> TyId {
        match pattern.optional {
            true => self.without_undefined(f.ty),
            false => f.ty,
        }
    }

    /// Matches the fields of the object types among a pattern's `parts` against the fields
    /// `have` of the same names (`Ctx::match_ty`).
    pub(crate) fn match_part_fields(
        &mut self,
        parts: &[TyId],
        have: &[ShapeField],
        slots: &mut [Option<TyId>],
    ) -> bool {
        let mut ok = true;
        for &p in parts {
            if !self.is_object_type(p) {
                continue;
            }
            for f in self.public_fields(p) {
                if let Some(a) = have.iter().find(|a| a.name == f.name) {
                    let from = self.inferred_from(&f, a);
                    ok &= self.match_ty(f.ty, from, slots);
                }
            }
        }
        ok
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
