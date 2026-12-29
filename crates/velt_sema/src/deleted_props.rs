//! Properties of object literals held as an `any` that may be absent (#6781). An object's field that
//! is always there can't be deleted, so `delete a.tag` of an `a: any = { tag: "a" }` would stop, and
//! `delete (a as T).tag` would make `a as T` a copy, whose writes are lost. The literal of a program
//! that deletes such a name gives the property the flag of an optional field.
//!
//! The names are those deleted through an `any`, or from a type dynamic values are converted to or
//! one such a type holds (`crate::object_view_demand::Views`). They are known once the bodies are
//! checked: the next round assumes them (`crate::rounds`, `Assumed::deleted`). A `delete` from
//! another object's type doesn't count, as an array of objects whose fields may be absent is no `R[]`
//! as it is, and each read of one through a cast converts it.
//!
//! **Other values.** The same for a write through a type that such a literal is converted to, of a
//! value its property can't hold: `v.u = "x"` of a `v: { u: number | string }` that is an `any` made as
//! `{ u: 1 }`. The object is one in JavaScript, which holds both, so where it is seen again the property
//! holds anything from the next round on (`view_refusal/tested.rs`).

use rustc_hash::FxHashSet;

use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use crate::anon::ShapeField;
use crate::body::lazy_std::Assumed;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, TyId, TyKind};
use crate::object_copies::holds_by;

impl FnCx<'_, '_> {
    /// `delete o.name` of the program's own code, of an `o` of type `t` (`None`: an `any`).
    pub(crate) fn note_deleted(&mut self, t: Option<TyId>, name: &str) {
        let deleted = &mut self.cx.object_impls.views.deleted;
        if !self.cx.scopes[self.module].is_std && !deleted.iter().any(|d| d.0 == t && d.1 == name) {
            deleted.push((t, name.to_string()));
        }
    }

    /// Is property `name`, of type `t`, of an object literal held as an `any` one that may be
    /// deleted (module docs)? Not a function, which can't be deleted yet.
    fn may_be_deleted(&mut self, name: &ast::Ident, t: TyId) -> bool {
        let ty = &self.cx.ty;
        ty.opt_payload(t).is_none()
            && !matches!(ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
            && (self.cx.dynamic(t).is_some() || !matches!(ty.kind(t), TyKind::Dyn(..)))
            && !ty.is_bottom(t)
            && self.deletes_member(&name.name)
    }

    /// Property `name` with value `h` of an object literal, held as an `any` (`dynamic`) or not: the
    /// value and the field it is stored in, optional where it may be deleted (module docs).
    pub(crate) fn deletable_field(
        &mut self,
        name: &ast::Ident,
        h: hir::Expr,
        dynamic: bool,
    ) -> (hir::Expr, ShapeField) {
        let widens = dynamic && self.widens_member(&name.name);
        if widens && self.cx.dynamic(h.ty).is_some() {
            let own = &mut self.cx.object_impls.views.own_anys;
            if !own.contains(&name.name) {
                own.push(name.name.clone());
            }
        }
        let h = match self.any_ty().filter(|_| widens) {
            Some(any) => self.coerce(h, any),
            None => h,
        };
        let mut field = ShapeField::plain(&name.name, h.ty);
        field.optional = dynamic && self.may_be_deleted(name, h.ty);
        // (An absent one that holds anything reads as `undefined` by itself.)
        if !field.optional || self.cx.dynamic(h.ty).is_some() {
            return (h, field);
        }
        let maybe = self.cx.ty.option_of(h.ty, hir::Nothing::Undefined);
        (self.coerce(h, maybe), field)
    }

    /// Does a property `name` of an object literal held as an `any` hold anything (module docs)?
    pub(crate) fn widens_member(&self, name: &str) -> bool {
        let names = &self.cx.object_impls.views.widened;
        !names.is_empty() && !self.cx.scopes[self.module].is_std && names.iter().any(|n| n == name)
    }

    /// May a property `name` of an object literal held as an `any` be deleted (module docs)?
    pub(crate) fn deletes_member(&self, name: &str) -> bool {
        let names = &self.cx.object_impls.views.absent;
        !names.is_empty() && !self.cx.scopes[self.module].is_std && names.iter().any(|n| n == name)
    }
}

impl Ctx<'_> {
    /// Did this round find names (module docs) the round didn't assume? They are assumed from the
    /// next one on.
    pub(crate) fn deleted_grown(&mut self, assumed: &mut Assumed) -> bool {
        let deleted = std::mem::take(&mut self.object_impls.views.deleted);
        let mut new: Vec<String> = vec![];
        for (t, name) in deleted {
            // (No name: a key known only at run time.)
            if !name.is_empty()
                && !assumed.deleted.contains(&name)
                && !new.contains(&name)
                && t.is_none_or(|t| self.converted_to(t))
            {
                new.push(name);
            }
        }
        if new.is_empty() {
            return false;
        }
        self.keep_literal_names(&mut new);
        assumed.deleted.extend(new.iter().cloned());
        assumed.deleted.sort();
        !new.is_empty()
    }

    /// Leaves those of `names` that a property of one of the program's object literals has.
    pub(crate) fn keep_literal_names(&self, names: &mut Vec<String>) {
        if names.is_empty() {
            return;
        }
        let mut written = Properties::default();
        for m in self.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut written);
        }
        names.retain(|n| written.0.contains(n.as_str()));
    }

    /// Is a dynamic value converted to object type `t`, or to a type that holds one (`delete p.in.a` of
    /// `p = raw as P`)?
    fn converted_to(&mut self, t: TyId) -> bool {
        let t = self.present(t);
        let views = &self.object_impls.views;
        let mut to: Vec<TyId> = views.targets.clone();
        to.extend(&views.members);
        to.extend(&views.elements);
        to.extend(views.given.iter().map(|g| g.0));
        let mut is = |cx: &mut Ctx, x: TyId| x == t || cx.one_type(x, t);
        let mut looked = FxHashSet::default();
        views.generic || (to.into_iter()).any(|x| holds_by(self, x, &mut is, &mut looked))
    }
}

/// The names of the properties the program's object literals write.
#[derive(Default)]
struct Properties<'a>(FxHashSet<&'a str>);

impl<'a> Visit<'a> for Properties<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Object(props) = &e.kind {
            for p in props {
                if let ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) = p {
                    self.0.insert(&k.name);
                }
            }
        }
    }
}
