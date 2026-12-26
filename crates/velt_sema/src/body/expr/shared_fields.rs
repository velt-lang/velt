//! Which member of a union an object becomes, by the fields the two have in common (#7635).
//!
//! An object type or interface whose fields are all optional takes any object, and keeps none of
//! the fields it doesn't name: `{ r, g }` as `Sides` of `Colour | Sides` (`interface Sides {
//! top?: Colour }`) would be an empty `Sides`. So the member with most of the object's fields is
//! tried first, and one with none of them is not tried when all of its own are optional, as in
//! TypeScript, which refuses that conversion ("has no properties in common", TS2559).

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// The fields of a value of type `ty` that a conversion to another object type copies by
    /// name. `None` for a class's object, which is converted as it is, for one without fields,
    /// for one of a type with an error in it and for a value that is no object.
    pub(super) fn names_converted(&self, ty: TyId) -> Option<Vec<String>> {
        let class = |(d, _)| self.is_class_def(d);
        if self.adt_of(ty).is_some_and(class) || self.cx.ty.has_error(ty) {
            return None;
        }
        self.field_names(ty).filter(|names| !names.is_empty())
    }

    /// How many of an object's fields `names` the object type or interface `t` doesn't have; 0 for
    /// another type, and for a `Record`, which has any.
    pub(super) fn names_missing(&self, names: &[String], t: TyId) -> usize {
        let Some(has) = self
            .field_names(t)
            .filter(|_| self.record_args(t).is_none())
        else {
            return 0;
        };
        names.iter().filter(|&n| !has.contains(n)).count()
    }

    /// Has the object type or interface `t` only optional fields, and none of `names`?
    pub(super) fn shares_no_field(&self, names: &[String], t: TyId) -> bool {
        self.names_missing(names, t) == names.len() && self.only_optional_fields(t)
    }

    fn only_optional_fields(&self, t: TyId) -> bool {
        let absent = |ty: TyId| (self.cx.ty.nothing_of(ty)).is_some_and(|n| n.has_undefined());
        if let Some((d, _)) = self.cx.iface_member(t) {
            return self.cx.iface(d).is_some_and(|i| {
                i.methods.is_empty()
                    && !i.fields.is_empty()
                    && i.fields.iter().all(|f| f.optional || absent(f.ty))
            });
        }
        let Some((d, _)) = self.adt_of(t).filter(|&(d, _)| !self.is_class_def(d)) else {
            return false;
        };
        self.cx.adt(d).is_some_and(|a| {
            !a.fields.is_empty() && a.fields.iter().all(|f| f.optional || absent(f.ty))
        })
    }

    /// `h as target` for an object that shares no field with a member of the union `target`: that
    /// member, as TypeScript lets a cast say.
    pub(super) fn cast_to_apart_member(
        &mut self,
        mut h: hir::Expr,
        target: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let union = self.cx.ty.core(target).unwrap_or(target);
        let members = self.cx.union_members(union).unwrap_or_default();
        let Some(names) = self.names_converted(h.ty) else {
            return Err(h);
        };
        for (v, &m) in members.iter().enumerate() {
            if !self.shares_no_field(&names, m) {
                continue;
            }
            h = match self.try_coerce(h, m) {
                Ok(c) => {
                    let u = self.member_variant(v, c, union, &members);
                    return self.try_coerce(u, target);
                }
                Err(back) => back,
            };
        }
        Err(h)
    }

    /// For an object of type `found` no member of the union `expected` takes: that a struct has
    /// its fields, and which members share none.
    pub(super) fn shared_fields_note(&mut self, expected: TyId, found: TyId) -> Option<String> {
        let members = self.cx.union_members(expected)?;
        let names = self.names_converted(found)?;
        let apart = (members.iter()).find(|&&m| self.shares_no_field(&names, m))?;
        let e = self.cx.display(*apart);
        let has: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        let has = has.join(", ");
        let apart = format!("the object has {has}, and `{e}` has none of them");
        let same = |m: TyId| {
            self.is_struct(m)
                && (self.field_names(m)).is_some_and(|has| has.len() == names.len())
                && self.names_missing(&names, m) == 0
        };
        let Some(&s) = members.iter().find(|&&m| same(m)) else {
            return Some(apart);
        };
        let s = self.cx.display(s);
        Some(format!(
            "{apart}; `{s}` has them, but it is a struct, which an object is only when it is made as one: give the object its type where it is written, `const x: {s} = {{ ... }}`"
        ))
    }
}
