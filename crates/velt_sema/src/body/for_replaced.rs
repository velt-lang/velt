//! A `for…of` variable that the body assigns (`for (let { name } of rows) { name += "!"; }`): it is the
//! loop's own, and the array keeps its element. A variable of a copied type is a copy as it is
//! (`BindCtx::Elem`); any other refers to the element, so such a loop gets a declaration in its body:
//! `for (const <value> of rows) { let { name } = <value>; … }`. One that only a closure assigns has a
//! cell of its own (`moves/elements.rs`).

use velt_syntax::ast::{self, PatternKind as P};

use super::assigned::{assigned_outside_closures, Assigned};
use super::for_iter::ForOfParts;
use super::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Does the body of loop `p`, over elements of type `elem`, assign a variable of its pattern that
    /// would refer to a part of the element?
    pub(super) fn replaces_held(&mut self, p: &ForOfParts<'_>, elem: TyId) -> bool {
        if p.kind != ast::VarKind::Let {
            return false;
        }
        let assigned = assigned_outside_closures(p.body);
        !assigned.is_empty() && self.binds_held(p.pattern, elem, &assigned)
    }

    /// Does `p`, taking a `t` apart, bind one of `names` to a value of a type that isn't copied?
    fn binds_held(&mut self, p: &ast::Pattern, t: TyId, names: &Assigned<'_>) -> bool {
        match &p.kind {
            P::Ident(id) => {
                names.contains_key(id.name.as_str())
                    && !self.cx.is_copy(t)
                    && !self.cx.ty.is_bottom(t)
            }
            P::Object { fields, .. } => fields.iter().any(|(name, sub)| {
                let field = self.field_of(t, &name.name);
                field.is_some_and(|(_, fty)| self.binds_held(sub, fty, names))
            }),
            P::Array { elems, .. } => {
                let parts = match self.cx.ty.kind(t) {
                    TyKind::Tuple(ts) => ts.clone(),
                    TyKind::Array(e) => vec![*e; elems.len()],
                    _ => return false,
                };
                (elems.iter().zip(parts)).any(|(sub, t)| self.binds_held(sub, t, names))
            }
            P::Default { pattern, .. } => self.binds_held(pattern, t, names),
            P::Wildcard => false,
        }
    }
}
