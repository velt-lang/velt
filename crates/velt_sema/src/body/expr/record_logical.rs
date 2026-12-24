//! `r[k] ??= v`, `r[k] ||= v` and `r[k] &&= v` on a `Record` (also `r.name ??= v`). As in JS,
//! the record and the key are evaluated once, then the key is read, and only when the value
//! read does not decide the result is `v` evaluated and stored:
//!
//! ```text
//! { const <receiver> = r;            // only when evaluating `r` again may differ
//!   const <key> = k;                 // likewise
//!   const <old> = <receiver>[<key>]; // `V | null` on an open record: a missing key
//!   if (<old> == null / !<old> / <old>) { const <new> = v; <receiver>[<key>] = <new>; <new> }
//!   else <old> }
//! ```
//!
//! A missing key reads as `null` here (JS's `undefined`), which is falsy: `||=` stores and
//! `&&=` keeps it missing. For `??=` and `||=` the value is the stored or the kept value, so it
//! has the type `V` (TypeScript's type of the expression).
//!
//! A named member of a record's view (`crate::index_signatures`) has its declared type in place
//! of `V`: `r.xs ??= []` stores a `number[]` for `xs?: number[]`, and `r.xs` is one after it.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::{block, stmt};
use super::assign_paths::is_pure_value;
use super::record::{record_parts, RecordKey};
use super::setters::synth;
use crate::body::narrow::Fact;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, UseMode};

const KEY: &str = "<key>";
const OLD: &str = "<old>";
const NEW: &str = "<new>";

impl FnCx<'_, '_> {
    /// `target op= value` (`op`: `??`, `||` or `&&`) where `obj`, the checked object of
    /// `target`, is a record. `as_value`: the result is used.
    pub(super) fn record_logical(
        &mut self,
        obj: hir::Expr,
        target: &ast::Expr,
        op: ast::BinaryOp,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        let (object, key) = record_parts(target);
        let (k, v) = self
            .record_args(obj.ty)
            .expect("ICE: record write on a non-record");
        let member = self.record_view_key_ty(obj.ty, &key);
        // `r["n"]` of a named member is `r.n`.
        let prop = match (&key, member) {
            (RecordKey::Index(e), Some(_)) => self.view_key(obj.ty, e),
            _ => None,
        };
        let key = prop.as_ref().map_or(key, RecordKey::Name);
        let closed = self.record_keys(k).is_some();
        if let (true, RecordKey::Name(id)) = (closed, &key) {
            if !self.record_has_key(k, &id.name, id.span) {
                self.check_args_loose(std::slice::from_ref(value));
                return self.error_expr(span);
            }
        }
        if !self.require_mutable(&obj, "assign to a key of") {
            self.check_args_loose(std::slice::from_ref(value));
            return self.error_expr(span);
        }
        let mut stmts = vec![];
        self.push_scope();
        let recv = self.receiver_once(obj, object, Some(value), &mut stmts);
        // The key, evaluated once, before `value` (which may change what it names).
        let key_ref = synth(
            ast::ExprKind::Ident(ast::Ident {
                name: KEY.into(),
                span,
            }),
            span,
        );
        let key = match key {
            RecordKey::Index(e) if !(key.side_effect_free() && is_pure_value(value)) => {
                let kh = match k == self.cx.ty.str_ {
                    // A symbol or `string | symbol` key stays one (the record's symbol table).
                    true => {
                        let kh = self.payload_expr(e, None, Want::Move);
                        if self.any_key_type(kh.ty) {
                            // Converted at the read and at the write, as in JavaScript.
                            self.share_if_place(kh)
                        } else if self.symbolic_key_type(kh.ty) {
                            kh
                        } else if self.number_property_key(kh.ty) {
                            self.property_key_of(kh)
                        } else {
                            self.string_key_of(k, kh)
                        }
                    }
                    false => {
                        let kh = self.index_key_arg(k, e, Want::Move);
                        self.coerce(kh, k)
                    }
                };
                self.bind_temp(KEY, kh, &mut stmts);
                RecordKey::Index(&key_ref)
            }
            key => key,
        };
        let old_val = match (key, member) {
            (RecordKey::Name(id), Some(_)) => self.record_member_read(recv.clone(), id, span),
            _ => self.record_read(recv.clone(), key, span),
        };
        let old_ty = old_val.ty;
        let old = self.bind_temp(OLD, old_val, &mut stmts);
        let old_ref = synth(
            ast::ExprKind::Ident(ast::Ident {
                name: OLD.into(),
                span,
            }),
            span,
        );
        let cond = self.decides(op, old_ref, span);
        let unit = self.cx.ty.unit;
        // The type the value is stored as, and the expression's.
        let (new_val, v) = match member {
            Some(m) => self.stored_member(value, m),
            None => (self.expr_coerce(value, v, Want::Move), v),
        };
        if new_val.ty != v && !self.cx.ty.is_bottom(new_val.ty) {
            // Reported by the conversion: storing it would report it again.
            self.pop_scope();
            return self.error_expr(span);
        }
        let present = self.cx.ty.nothing_of(v).is_none();
        if !as_value {
            let set = self.record_set_checked(recv, key, new_val, span);
            let then = self.mk(
                H::Block(block(
                    vec![stmt(hir::StmtKind::Expr(set), span)],
                    None,
                    span,
                )),
                unit,
                span,
            );
            let els = self.mk(H::Block(block(vec![], None, span)), unit, span);
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(els),
            };
            let skip = self.mk(kind, unit, span);
            stmts.push(stmt(hir::StmtKind::Expr(skip), span));
            self.pop_scope();
            self.narrow_logical(op, target, present);
            return self.mk(H::Block(block(stmts, None, span)), unit, span);
        }
        // The value: `<new>` where it was stored, else `<old>`. For `??=` and `||=` the old
        // value is non-null where it decides, so the result is a `V`; `&&=` keeps a missing
        // key's `null`.
        let ty = match op {
            ast::BinaryOp::And => old_ty,
            _ => v,
        };
        let mut set = vec![];
        let new = self.bind_temp(NEW, new_val, &mut set);
        let new_ref = synth(
            ast::ExprKind::Ident(ast::Ident {
                name: NEW.into(),
                span,
            }),
            span,
        );
        let call = self.record_call_keyed(
            recv,
            velt_common::std_key!(record_set),
            key,
            std::slice::from_ref(&new_ref),
            span,
        );
        set.push(stmt(hir::StmtKind::Expr(call), span));
        let then_val = self.read_temp(new, v, span);
        let then_val = self.coerce(then_val, ty);
        let then = self.mk(H::Block(block(set, Some(then_val), span)), ty, span);
        let old_val = if ty == old_ty {
            self.read_temp(old, old_ty, span)
        } else if self.cx.ty.nothing_of(old_ty).is_none() {
            // Narrowed to hold a value already.
            let old_val = self.read_temp(old, old_ty, span);
            self.coerce(old_val, ty)
        } else {
            let base = self.mk(H::Local(old, UseMode::Borrow), old_ty, span);
            let mode = self.use_mode(ty, Want::Move);
            self.mk(H::UnwrapSome(Box::new(base), mode), ty, span)
        };
        let els = self.mk(H::Block(block(vec![], Some(old_val), span)), ty, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let pick = self.mk(kind, ty, span);
        self.pop_scope();
        self.narrow_logical(op, target, present);
        self.mk(H::Block(block(stmts, Some(pick), span)), ty, span)
    }

    /// `value` stored in a member declared as `m` (`T | undefined` for an optional one), and the
    /// type it has there: `T` when it is never a nothing.
    fn stored_member(&mut self, value: &ast::Expr, m: TyId) -> (hir::Expr, TyId) {
        let payload = self.cx.ty.core(m).unwrap_or(m);
        // A `T` is asked for only where the value can't be a nothing (`c ? 1 : undefined`).
        let hint = match self.never_nothing_with(value, payload) {
            true => payload,
            false => m,
        };
        let h = self.expr(value, Some(hint), Want::Move);
        let ty = match self.cx.ty.nothing_of(h.ty) {
            None if self.cx.dynamic(h.ty).is_none() => payload,
            _ => m,
        };
        (self.coerce(h, ty), ty)
    }

    /// What `target op= value` says of `target` afterwards: it holds a value after `??=` and
    /// `||=` with a value that is `present`, never a nothing (`key_narrow`).
    fn narrow_logical(&mut self, op: ast::BinaryOp, target: &ast::Expr, present: bool) {
        if op == ast::BinaryOp::And && present {
            return;
        }
        self.unnarrow_fields(target);
        if present {
            if let Some(t) = self.field_token(target) {
                self.narrow(&Fact::NonNull(t));
            }
        }
    }
}
