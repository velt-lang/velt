//! `delete o.f` (or `delete o["f"]`) of an optional field `f?: T` of an object type or an
//! interface, which TypeScript allows (TS2790 refuses it for a required field). Velt keeps such
//! a field as its value or nothing, an absent field and one holding `undefined` being one state
//! (`crate::absent_fields`), or keeps "absent" apart with a presence flag
//! (`hir::FieldDef::presence`). Deleting it assigns it `Intrinsic::FieldAbsent`: its value is
//! `undefined` and its flag clear (velt_vir `assign_expr`), and the `delete` is `true`, as in
//! JavaScript. `"f" in o` is then `false`, and `Object.keys`, `JSON.stringify` and `console.log`
//! leave it out, as Node does. `crate::absent_fields` doesn't count that assignment as a store of
//! `undefined`.
//!
//! A class's optional field is an own property from construction (TypeScript-compiled classes
//! define it), which Velt has no way to remove: it stays refused.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::accessor_rmw::block;
use super::record_call::RecordKey;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::symbols::Presence;

/// Is `e` a variable or a chain of fields of one, which can be read twice?
fn is_path(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_path(object),
        ast::ExprKind::Paren(x) => is_path(x),
        _ => false,
    }
}

/// The object of [`FnCx::delete_of_object`].
const HELD: &str = "<held>";

impl FnCx<'_, '_> {
    /// `delete operand` of an optional field (`None`: `operand` is not one).
    pub(super) fn delete_optional(
        &mut self,
        operand: &ast::Expr,
        object: &ast::Expr,
        key: &RecordKey,
        span: Span,
    ) -> Option<hir::Expr> {
        let name = match key {
            RecordKey::Name(p) => p.name.clone(),
            RecordKey::Index(i) => match &i.kind {
                ast::ExprKind::Lit(ast::Lit::Str(s)) => s.clone(),
                _ => return None,
            },
            RecordKey::Computed(_) => return None,
        };
        let t = self.trial_type(object)?;
        let presence = self.cx.declared_presence(t, &name);
        if presence.is_none() || presence == Some(Presence::No) {
            return None;
        }
        let (optional, readonly) = self.field_flags(t, &name).unwrap_or((false, false));
        let refuse = |cx: &mut Self, d: Diagnostic| {
            cx.cx.error(d);
            Some(cx.error_expr(span))
        };
        if readonly {
            return refuse(self, Diagnostic::error(
                "the operand of a `delete` operator cannot be a read-only property (TypeScript's TS2704)",
                span,
            ));
        }
        match presence {
            Some(Presence::Optional(_)) => {}
            Some(Presence::Yes) if optional && self.cx.class_of(t).is_some() => {
                let d = Diagnostic::error(format!("cannot `delete` a field of class `{}`", self.cx.display(t)), span)
                    .with_note("a class's field is an own property of every instance from construction, which Velt has no way to remove: assign it `undefined` instead");
                return refuse(self, d);
            }
            _ => {
                return refuse(
                    self,
                    Diagnostic::error(
                        "the operand of a `delete` operator must be optional (TypeScript's TS2790)",
                        span,
                    ),
                );
            }
        }
        self.note_deleted(Some(t), &name);
        if !is_path(object) && self.may_be_typed_proxy(t) {
            return self.delete_from_value(operand, object, key, span);
        }
        if self.keys_of_object(t) {
            return Some(self.delete_of_object(operand, object, (&name, t), span));
        }
        Some(self.delete_assigned(operand, object, (&name, t), span))
    }

    /// [`Self::delete_optional`] through an interface whose object is asked for its keys
    /// (`FnCx::keys_of_object`): an object literal lets its key go. Any other object keeps it, a class
    /// instance, a frozen one or a proxy, and is given what a `delete` is elsewhere ([`Self::delete_assigned`]):
    /// `{ const o = object; anyDelete(o, "f", true) || <delete o.f> }`.
    fn delete_of_object(
        &mut self,
        operand: &ast::Expr,
        object: &ast::Expr,
        (name, t): (&str, hir::TyId),
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.delete_assigned(operand, object, (name, t), span);
        };
        self.note_dyn_members();
        self.note_dynamic_write(name, span);
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span,
        };
        self.push_scope();
        let mut lets = vec![];
        let held = self.expr(object, None, Want::Borrow);
        let held = self.share_if_place(held);
        let held = self.named_temp(HELD, held, &mut lets);
        let held = self.share_if_place(held);
        let asked = vec![
            self.coerce(held, any),
            self.str_lit(name, span),
            self.bool_lit_at(true, span),
        ];
        let bool_ = self.cx.ty.bool_;
        let gone = self.intrinsic(hir::Intrinsic::AnyDelete, asked, bool_, span);
        let proxy = match self.uses_proxy() {
            true => self.cx.prelude_adt("Proxy"),
            false => None,
        };
        let gone = match proxy {
            Some(proxy) => {
                let read = synth(ast::ExprKind::Ident(ident(HELD)), span);
                let read = self.expr_coerce(&read, any, Want::Move);
                let pat = self.pat(hir::PatKind::InstanceOf(proxy), any, span);
                let is = self.bool_match(read, Some(pat), span);
                let kind = H::If {
                    cond: Box::new(is),
                    then: Box::new(self.bool_lit_at(false, span)),
                    els: Box::new(gone),
                };
                self.mk(kind, bool_, span)
            }
            None => gone,
        };
        let object = synth(ast::ExprKind::Ident(ident(HELD)), span);
        let member = ast::ExprKind::Member {
            object: Box::new(object.clone()),
            prop: ident(name),
            optional: false,
        };
        let els = self.delete_assigned(&synth(member, span), &object, (name, t), span);
        let kind = H::If {
            cond: Box::new(gone),
            then: Box::new(self.bool_lit_at(true, span)),
            els: Box::new(els),
        };
        let value = self.mk(kind, bool_, span);
        self.pop_scope();
        self.mk(H::Block(block(lets, Some(value), span)), bool_, span)
    }

    /// `delete operand` as an assignment of `Intrinsic::FieldAbsent` (module docs).
    fn delete_assigned(
        &mut self,
        operand: &ast::Expr,
        object: &ast::Expr,
        (name, t): (&str, hir::TyId),
        span: Span,
    ) -> hir::Expr {
        let undefined = synth(ast::ExprKind::Lit(ast::Lit::Undefined), span);
        let assign = synth(
            ast::ExprKind::Assign {
                op: None,
                target: Box::new(operand.clone()),
                value: Box::new(undefined),
            },
            span,
        );
        let unit = self.cx.ty.unit;
        let bool_ = self.cx.ty.bool_;
        let guard = match self.cx.object_impls.views.lost.contains(&operand.span) {
            true => Some(self.lost_record_write(name, true, span)),
            false => self.frozen_delete_check(object, t, name, span),
        };
        let mut assigned = self.expr(&assign, Some(unit), Want::Move);
        // Absent, not a present `undefined`: a presence flag is cleared (velt_vir `assign_expr`).
        // The value is the `undefined` made above, also where a dynamic field (`a?: any`)
        // converted it. The frozen test of an assignment, which comes with its value, goes: a
        // `delete` has its own.
        if let H::Assign { value, .. } = &mut assigned.kind {
            value.kind = H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldAbsent),
                args: vec![],
            };
        }
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(assigned),
            span,
        };
        let stmts = guard.into_iter().chain([stmt]).collect();
        let yes = self.mk(H::Lit(hir::Lit::Bool(true)), bool_, span);
        let plain = self.mk(H::Block(block(stmts, Some(yes), span)), bool_, span);
        self.delete_through_proxy(object, name, t, plain, span)
    }

    /// `delete (o as unknown as M).f`, `delete f().f` or `delete xs[i].f` of an object that may be a
    /// typed proxy or a view, which [`Self::delete_through_proxy`] reads twice: read once into a
    /// temporary, whose field is deleted.
    fn delete_from_value(
        &mut self,
        operand: &ast::Expr,
        object: &ast::Expr,
        key: &RecordKey,
        span: Span,
    ) -> Option<hir::Expr> {
        self.push_scope();
        let mut lets = vec![];
        let h = self.expr(object, None, Want::Borrow);
        let h = self.share_if_place(h);
        let name = format!("<delete@{}>", span.lo);
        self.named_temp(&name, h, &mut lets);
        let at = object.span;
        let read = synth(ast::ExprKind::Ident(ast::Ident { name, span: at }), at);
        let mut of_temp = operand.clone();
        if let ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } =
            &mut of_temp.kind
        {
            **object = read.clone();
        }
        let deleted = self.delete_optional(&of_temp, &read, key, span);
        self.pop_scope();
        deleted.map(|d| self.with_lets(lets, d))
    }

    /// `delete o.f` where `o` may be a typed proxy or a view (`FnCx::may_be_typed_proxy`):
    /// `IsTypedProxy(o) ? anyDeleteProxy(o, "f") : plain`, so a proxy runs its `deleteProperty`
    /// trap (a view's deletes the field of the object it views) and `Object.keys` then leaves the
    /// key out, as in Node. `o` is read twice, so only a variable or a chain of fields of one.
    fn delete_through_proxy(
        &mut self,
        object: &ast::Expr,
        name: &str,
        t: hir::TyId,
        plain: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        if !is_path(object) || !self.may_be_typed_proxy(t) {
            return plain;
        }
        let bool_ = self.cx.ty.bool_;
        let x = self.expr(object, None, Want::Borrow);
        let cond = self.intrinsic(hir::Intrinsic::IsTypedProxy, vec![x], bool_, span);
        let key = synth(ast::ExprKind::Lit(ast::Lit::Str(name.to_string())), span);
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let then = hooks::any_delete_proxy(ty::Any::of(object.clone()), ty::Any::of(key))
            .check(self, span);
        self.typed_proxy_branch = outer;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(plain),
        };
        self.mk(kind, bool_, span)
    }

    /// Whether field `name` of a value of type `t` (an object type, a class and its bases, an
    /// interface) is optional and whether it is `readonly`.
    fn field_flags(&self, t: hir::TyId, name: &str) -> Option<(bool, bool)> {
        let flags = |f: &crate::defs::FieldInfo| (f.optional, f.readonly);
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => {
                let mut d = *d;
                for _ in 0..32 {
                    let a = self.cx.adt(d)?;
                    if let Some(f) = a.fields.iter().find(|f| f.name == name) {
                        return Some(flags(f));
                    }
                    d = a.base.and_then(|b| self.cx.class_of(b))?.0;
                }
                None
            }
            TyKind::Dyn(d, _) => self
                .cx
                .iface(*d)?
                .fields
                .iter()
                .find(|f| f.name == name)
                .map(flags),
            _ => None,
        }
    }
}
