//! Writing a member every member of a union has (#379): `u.value = v` for a
//! `u: HTMLInputElement | HTMLTextAreaElement` (sigx's patchProp), which TypeScript allows when
//! each member has a writable `value` of the type `v` converts to. It is a match on the member,
//! each arm writing the field of the member it holds (through the interface's setter, or the
//! object's own field), in Node's order: `u` first (held when `v` could change what it names),
//! then `v`, once, then the write into the object `u` gave. Afterwards nothing is known of
//! `u.value` any more, as after any assignment.
//!
//! Each arm's write is an ordinary assignment to the member bound in it (`<m>.value = <v>`), so it
//! is checked and lowered as one; so are `u.n += v` and `u.n++` (#6344), and one whose value is used,
//! which is the arms'. `u` may be an element, a field of one or a call's result (`rows[i].x.n = 7`,
//! `get().n = 7`). Only a field every member has, writable (not `readonly`, not a getter alone), of
//! one type; anything else keeps the error a write through a union value has (`discriminated.rs`
//! `union_field`), as does a compound `=` whose value could change what the target reads, as that is
//! read first.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind};

use super::assign_paths::is_pure_value;
use super::iface_nested::NestedWrite;
use super::object_builtins::strip_parens;
use super::union_members::{ident, synth};

impl FnCx<'_, '_> {
    /// The write `w` to `target` when that is `<u>.prop` on a union whose members all have a
    /// writable field `prop` of one type (module docs), and whether it has a value; `None`
    /// otherwise.
    pub(super) fn union_member_write(
        &mut self,
        w: NestedWrite,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<(hir::Expr, bool)> {
        let value = match w {
            NestedWrite::Assign(Some(_), v) if !is_pure_value(v) => return None,
            NestedWrite::Assign(_, v) => Some(v),
            NestedWrite::Update(..) => None,
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &strip_parens(target).kind
        else {
            return None;
        };
        let uty = self.peek_union_ty(object)?;
        let name = &prop.name;
        self.common_writable_field(uty, name)?;
        // As in Node: the object first (held when the value could change what it names), then
        // the value, once, then the write into the object the first step gave.
        let mut stmts = vec![];
        let obj = self.expr(object, None, Want::Borrow);
        let obj = self.receiver_once(obj, object, value, &mut stmts);
        let Some(fty) = self.common_writable_field(obj.ty, name) else {
            // The checked object's type differs from the peek's (a read that narrows): the error
            // a write through a union value has.
            let un = self.cx.display(obj.ty);
            self.cx.err(
                format!("cannot assign `{name}` of a union value `{un}`"),
                prop.span,
            );
            if let Some(value) = value {
                self.expr(value, None, Want::Borrow);
            }
            return Some((self.error_expr(span), false));
        };
        let tmp_name = format!("<union write {}>", span.lo);
        // The value of a plain `=`, once, before the arms; a compound one's is pure, and is read in
        // the arm, as what it is depends on the operator (`s += 1` of a string).
        if let NestedWrite::Assign(None, value) = w {
            let v = self.expr_coerce(value, fty, Want::Move);
            let tmp = self.hidden_name(&tmp_name, fty, span);
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: tmp,
                    init: Some(v),
                },
                span,
            });
        }
        let mut valued = as_value;
        let arms = self.member_arms(&obj, span, |s, member| {
            let part = synth(
                ast::ExprKind::Member {
                    object: Box::new(ident(member, target.span)),
                    prop: prop.clone(),
                    optional: false,
                },
                target.span,
            );
            let (body, has) = match w {
                NestedWrite::Assign(op, v) => {
                    let held = ident(&tmp_name, v.span);
                    let v = if op.is_some() { v } else { &held };
                    s.assign_or_value(op, &part, v, as_value, span)
                }
                NestedWrite::Update(op, prefix) => {
                    (s.update(op, prefix, &part, as_value, span), as_value)
                }
            };
            valued &= has;
            body
        });
        // What was known of `u.prop` before no longer holds (as after any assignment).
        self.unnarrow_fields(target);
        let ty = match arms.first() {
            Some(a) if valued => a.body.ty,
            _ => self.cx.ty.unit,
        };
        let kind = H::Match {
            scrutinee: Box::new(obj),
            arms,
        };
        let m = self.mk(kind, ty, span);
        Some((self.with_lets(stmts, m), valued))
    }

    /// The type of `e` when that is a union, checked on trial (everything the check records is
    /// rolled back; `e` is checked for real where it is used): of a variable, a path of fields or
    /// a cast of one, and of an element, a field of one or a call whose declared type is a union,
    /// which is asked first, as writes to an element's field are common.
    fn peek_union_ty(&mut self, e: &ast::Expr) -> Option<TyId> {
        let inner = match &strip_parens(e).kind {
            ast::ExprKind::Cast { expr, .. } => expr,
            _ => e,
        };
        // `this.f = v`, nearly every write in a class: `this` is of its class where nothing narrows it.
        if matches!(strip_parens(e).kind, ast::ExprKind::This) {
            if let Some(this) = self
                .declared_local("this")
                .filter(|&l| !self.is_narrowed(l))
            {
                let ty = self.f.locals[this.0 as usize].ty;
                self.cx.union_def(ty)?;
            }
        }
        if !super::method_value::is_path(inner) {
            let declared = self.declared_place(e)?;
            let core = self.cx.ty.core(declared).unwrap_or(declared);
            self.cx.union_def(core)?;
        }
        let ty = self.trial_with(|s| s.expr(e, None, Want::Borrow).ty)?;
        self.cx.union_def(ty).is_some().then_some(ty)
    }

    /// The type of an element, a field of one or a call's result, as declared: without checking an
    /// index.
    fn declared_place(&mut self, e: &ast::Expr) -> Option<TyId> {
        let e = strip_parens(e);
        if super::method_value::is_path(e) {
            return self.peek_ty(e);
        }
        match &e.kind {
            ast::ExprKind::Index {
                object,
                optional: false,
                ..
            } => {
                let t = self.declared_place(object)?;
                self.cx.ty.array_elem(t)
            }
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } => {
                let t = self.declared_place(object)?;
                self.field_of(t, &prop.name).map(|f| f.1)
            }
            ast::ExprKind::NonNull(x) => {
                let t = self.declared_place(x)?;
                Some(self.cx.ty.core(t).unwrap_or(t))
            }
            ast::ExprKind::Call { .. } => self.remembered_type(e),
            _ => None,
        }
    }

    /// The type of the writable field `name` every member of union `u` has, when it is one
    /// type: an interface's with a setter, or an object type's or class's own, not `readonly`.
    fn common_writable_field(&mut self, u: TyId, name: &str) -> Option<TyId> {
        let mut ty = None;
        for m in self.cx.union_members(u)? {
            let fty = match self.cx.ty.kind(m).clone() {
                TyKind::Dyn(..) => {
                    let f = self.iface_field_of(m, name)?;
                    // A field the interface declares has a setter slot; an implementation with a
                    // getter alone is refused by the arm's own write (`mark_part_written`).
                    if f.readonly || self.cx.setter_slot(f.iface, f.index).is_none() {
                        return None;
                    }
                    f.ty
                }
                TyKind::Adt(d, _) => {
                    let (i, fty) = self.cx.field_seen_from(m, name, None)?;
                    if self.cx.adt(d)?.fields.get(i as usize)?.readonly {
                        return None;
                    }
                    fty
                }
                _ => return None,
            };
            if ty.is_some_and(|t| t != fty) {
                return None;
            }
            ty = Some(fty);
        }
        ty
    }
}
