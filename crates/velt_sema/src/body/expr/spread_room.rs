//! A variable with a written type whose first value is an object literal with a spread
//! (`const x: A = { a: 2, ...n }`, #6344): the object has the spread's fields in JavaScript, which `A`
//! has no place for. Where the program could see that (`crate::object_copies::left_out`), the
//! variable's type has room for them: a `const` is an object of `A`'s fields and those, a `let`, which
//! may get another `A` later, a union of the two. So is an element or a field of the literal, which may
//! be written too (`const xs: A[] = [{ a: 2, ...n }]`).

use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::anon::ShapeField;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The type of the variable `v` of the written type `t`: `t`, or one with room (module docs).
    pub(crate) fn spread_room(&mut self, v: &ast::VarDecl, name: &ast::Ident, t: TyId) -> TyId {
        let Some(e) = &v.init else {
            return t;
        };
        if v.ty.is_none()
            || !super::spread_lost::has_spread(e)
            || self.cx.scopes[self.module].is_std
        {
            return t;
        }
        if !self.cx.object_copies.left_out.has_room(e.span) {
            if self.cx.object_copies.left_out.note_written(e.span) {
                self.spread_apart(e, t, e.span);
            }
            return t;
        }
        let mut made = vec![];
        let with = self.room(e, t, &mut made);
        let left = &mut self.cx.object_copies.left_out;
        left.rooms.push((e.span, name.name.clone(), made));
        let object = matches!(strip_parens(e).kind, ast::ExprKind::Object(_));
        match v.kind == ast::VarKind::Const && object {
            true => with,
            false => self.with_room(t, with, e),
        }
    }

    /// `t` and `with`, `t` with room, for what may be given either: an array with room, also
    /// one that may be missing, takes both.
    fn with_room(&mut self, t: TyId, with: TyId, e: &ast::Expr) -> TyId {
        let core = self.cx.ty.core(with).unwrap_or(with);
        if t == with || self.cx.ty.array_elem(core).is_some() {
            return with;
        }
        self.cx.union_of(&[t, with], false, e.span)
    }

    /// `t` with room for the fields spread in `e`, a value of it; `made`: the object types with room.
    fn room(&mut self, e: &ast::Expr, t: TyId, made: &mut Vec<TyId>) -> TyId {
        use ast::BinaryOp as B;
        // A union has a member with room, or is left as it is.
        if self.cx.union_def(t).is_some() || self.cx.dynamic(t).is_some() {
            return t;
        }
        if let TyKind::Option(p, n) = self.cx.ty.kind(t).clone() {
            let with = self.room(e, p, made);
            return self.cx.ty.option_of(with, n);
        }
        match &strip_parens(e).kind {
            ast::ExprKind::Cond { then, els, .. } => {
                let (a, b) = (self.room(then, t, made), self.room(els, t, made));
                self.with_room(a, b, e)
            }
            ast::ExprKind::Binary {
                op: B::And, rhs, ..
            } => self.room(rhs, t, made),
            ast::ExprKind::Binary {
                op: B::Or | B::Nullish,
                lhs,
                rhs,
            } => {
                let (a, b) = (self.room(lhs, t, made), self.room(rhs, t, made));
                self.with_room(a, b, e)
            }
            ast::ExprKind::Array(xs) => {
                let Some(elem) = self.cx.ty.array_elem(t) else {
                    return t;
                };
                let mut all = vec![elem];
                for x in xs {
                    let with = self.room(x, elem, made);
                    if !all.contains(&with) {
                        all.push(with);
                    }
                }
                match all.len() {
                    1 => t,
                    _ => {
                        let elem = self.cx.union_of(&all, false, e.span);
                        self.cx.ty.array(elem)
                    }
                }
            }
            ast::ExprKind::Object(props) if matches!(self.cx.ty.kind(t), TyKind::Adt(..)) => {
                self.object_room(props, t, made).unwrap_or(t)
            }
            _ => t,
        }
    }

    /// The object type of `t`'s fields, each with room for what `props` gives it, and those that the
    /// spreads of `props` give besides.
    fn object_room(
        &mut self,
        props: &[ast::ObjectProp],
        t: TyId,
        made: &mut Vec<TyId>,
    ) -> Option<TyId> {
        if !self.cx.is_object_type(t) {
            return None;
        }
        let (d, _) = self.adt_of(t)?;
        let names = self.field_names(t)?;
        let mut fields: Vec<ShapeField> = vec![];
        let mut wider = false;
        for name in &names {
            let mut ty = self.field_of(t, name)?.1;
            for p in props {
                if let ast::ObjectProp::KeyValue(k, v) = p {
                    if k.name == *name && !crate::symbols::is_computed_key(k) {
                        let with = self.room(v, ty, made);
                        wider |= with != ty;
                        ty = self.with_room(ty, with, v);
                    }
                }
            }
            let own = self.cx.adt(d)?.fields.iter().find(|f| f.name == *name)?;
            fields.push(ShapeField {
                ty,
                ..crate::anon::shape_field(own)
            });
        }
        for p in props {
            let ast::ObjectProp::Spread(x) = p else {
                continue;
            };
            let from = self.spread_type(x)?;
            for name in self.field_names(from).unwrap_or_default() {
                let ty = self.field_of(from, &name)?.1;
                let (source, _) = self.adt_of(from)?;
                let own = self
                    .cx
                    .adt(source)?
                    .fields
                    .iter()
                    .find(|f| f.name == name)?;
                // A later spread's field replaces an earlier one's, unless it may be absent.
                let of = ShapeField {
                    ty,
                    readonly: false,
                    ..crate::anon::shape_field(own)
                };
                match fields.iter_mut().find(|f| f.name == name) {
                    Some(f) if !names.contains(&name) => {
                        if of.optional || f.ty != of.ty {
                            return None;
                        }
                        *f = of;
                    }
                    Some(_) => {}
                    None => {
                        fields.push(of);
                        wider = true;
                    }
                }
            }
        }
        if !wider {
            return None;
        }
        let t = self.cx.anon_type_with(&fields, self.module);
        made.push(t);
        Some(t)
    }
}
