//! Literals in an object literal given for a type parameter bounded by a type with fields
//! (`k({ type: "x" })` of `k<A extends { type: "x" | "y" }>(a: A)`, #5916).

use velt_syntax::ast;

use super::super::args::Callable;
use super::super::object_builtins::strip_parens;
use crate::body::narrow::literal_of;
use crate::body::FnCx;
use crate::defs::Bound;
use crate::hir::{Nothing, TyId, TyKind};
use crate::literals::lit_matches;

impl FnCx<'_, '_> {
    /// The type to check object literal `arg` against for a parameter of type `T` that nothing
    /// fixed yet, or an array literal of such objects for a `T[]`: its own, where a literal keeps
    /// its literal type, and `null` or `undefined` the type of the field of `T`'s bound, as in
    /// TypeScript. Where more values than one are a `T`, a literal has the type of the bound's
    /// field too, which each of them fits. `None` where its own type meets the bound, or nothing
    /// of this would make it.
    pub(super) fn bound_literal_fields(
        &mut self,
        c: &Callable,
        arg: &ast::Expr,
        pty: TyId,
        slots: &[Option<TyId>],
    ) -> Option<TyId> {
        let elem = match self.cx.ty.kind(pty) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        };
        let TyKind::Param(k) = *self.cx.ty.kind(elem.unwrap_or(pty)) else {
            return None;
        };
        let k = k as usize;
        let bounds = c.bounds.get(k).cloned().unwrap_or_default();
        // `E extends Add | Clear`: the fields of each of them.
        let bound = c.constraints.get(k).copied().flatten();
        let union = bound
            .and_then(|u| self.cx.union_members(u))
            .unwrap_or_default();
        if bounds.is_empty() && union.is_empty() {
            return None;
        }
        if slots.get(k).is_none_or(Option::is_some) {
            return None;
        }
        let values: Vec<&ast::Expr> = match (elem, &strip_parens(arg).kind) {
            (Some(_), ast::ExprKind::Array(items)) => items.iter().collect(),
            (None, _) => vec![arg],
            _ => return None,
        };
        let mut given: Vec<(&str, &ast::Expr)> = vec![];
        for v in values {
            let ast::ExprKind::Object(props) = &strip_parens(v).kind else {
                return None;
            };
            for p in props {
                let ast::ObjectProp::KeyValue(name, value) = p else {
                    return None;
                };
                given.push((&name.name, value));
            }
        }
        let uses = c.params.iter().filter(|p| self.slot_param(p.ty) == Some(k));
        let one = elem.is_none() && uses.count() == 1;
        let mut kept: Vec<(String, TyId)> = vec![];
        let mut asked = vec![];
        for b in bounds {
            let args: Vec<TyId> = (b.args.iter())
                .map(|a| self.cx.subst_known(*a, slots))
                .collect();
            asked.push(Bound {
                iface: b.iface,
                args: args.clone(),
            });
            for f in self.cx.iface(b.iface)?.fields.clone() {
                let want = self.cx.subst(f.ty, &args);
                self.keep_literals((&f.name, want), &given, one, &mut kept);
            }
        }
        let names: Vec<&str> = given.iter().map(|(n, _)| *n).collect();
        for name in names {
            let wants: Vec<TyId> = (union.iter())
                .filter_map(|&m| self.cx.public_member_ty(m, name))
                .collect();
            if !wants.is_empty() {
                let want = self.cx.union_of(&wants, false, arg.span);
                self.keep_literals((name, want), &given, one, &mut kept);
            }
        }
        if kept.is_empty() {
            return None;
        }
        let own = self.trial_type(arg)?;
        // As it is where that meets the bound: nothing else changes for the program then.
        let in_scope = self.bounds.clone();
        let meets = match asked.is_empty() {
            true => bound.is_some_and(|u| self.constraint_holds(own, u)),
            false => asked.iter().all(|b| self.cx.satisfies(own, b, &in_scope)),
        };
        if meets {
            return None;
        }
        let object = match elem {
            Some(_) => self.cx.ty.array_elem(own)?,
            None => own,
        };
        let TyKind::Adt(d, _) = *self.cx.ty.kind(object) else {
            return None;
        };
        if self.cx.adt(d)?.kind != crate::hir::AdtKind::Anon {
            return None;
        }
        let mut fields = self.cx.public_fields(object);
        for (name, t) in kept {
            let f = fields.iter_mut().find(|f| f.name == name)?;
            // An optional field's own type is without the `undefined` the `?` adds.
            f.ty = match f.optional {
                true => self.cx.without_undefined(t),
                false => t,
            };
        }
        let object = self.cx.anon_type_with(&fields, self.module);
        Some(match elem {
            Some(_) => self.cx.ty.array(object),
            None => object,
        })
    }

    /// Notes in `kept` the type field `name` of `given` has where a `want` is asked for: one of its
    /// values is a literal that fits it only as such. `one`: that literal's own type.
    fn keep_literals(
        &mut self,
        (name, want): (&str, TyId),
        given: &[(&str, &ast::Expr)],
        one: bool,
        kept: &mut Vec<(String, TyId)>,
    ) {
        if kept.iter().any(|(n, _)| n == name) {
            return;
        }
        let values: Vec<&ast::Expr> = (given.iter())
            .filter(|(n, _)| *n == name)
            .map(|(_, v)| *v)
            .collect();
        let t = (values.iter()).find_map(|v| self.literal_kept_as(v, want));
        if let Some(t) = t {
            let t = if one { t } else { want };
            kept.push((name.to_string(), t));
        }
    }

    /// The type literal `e` keeps where a field of type `want` is asked for.
    fn literal_kept_as(&mut self, e: &ast::Expr, want: TyId) -> Option<TyId> {
        if self.cx.ty.has_error(want) || self.cx.has_type_params(want) {
            return None;
        }
        let nothing = match &strip_parens(e).kind {
            ast::ExprKind::Lit(ast::Lit::Null) => Some(Nothing::Null),
            ast::ExprKind::Lit(ast::Lit::Undefined) => Some(Nothing::Undefined),
            _ => None,
        };
        if let Some(n) = nothing {
            let takes = self.cx.ty.nothing_of(want)?;
            return (takes.join(n) == takes).then_some(want);
        }
        let lit = literal_of(strip_parens(e))?;
        let core = self.cx.ty.core(want).unwrap_or(want);
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        (members.into_iter())
            .find(|m| (self.cx.lit_value(*m)).is_some_and(|v| lit_matches(&v, &lit)))
    }
}
