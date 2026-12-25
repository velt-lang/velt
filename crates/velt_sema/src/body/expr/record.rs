//! `Record<K, V>` (docs/internals/design/record.md): the prelude class std/prelude/record.velt
//! with TypeScript's object syntax. `K` is `string` (an *open* record: keys may be missing) or a
//! union of string literal types / a string enum (a *closed* record: every key is present).
//!
//! - `r[k]`, `r.name`: `r[RECORD_GET](k)` (`V | undefined`) on open records, `r[RECORD_AT](k)` (`V`) on closed
//!   ones: the stored value itself, so modifying it modifies the record's entry (as in JS).
//! - `r[k] = v`: `r[RECORD_SET](k, v)`; on closed records `r[k] op= v` and `++`/`--` are
//!   `r[RECORD_SET](k, r[k] op v)`, so the receiver and key must be free of side effects (like
//!   setters). On open records the arithmetic forms are errors (`record_compound.rs`).
//!   `r[k] ??= v`, `||=` and `&&=` read the key once and store only when it does not decide the
//!   result, on open and closed records (`record_logical.rs`).
//! - `delete r[k]`: `r[RECORD_DELETE](k)` (open records only).
//! - An object literal where a record is expected: `{ let t = new Record(); t[RECORD_SET]("a", ..);
//!   t[RECORD_EXTEND](spread); t }` (`record_literal.rs`).
//! - A type-parameter key may stand for a closed key type: such a record is read as open (`V |
//!   undefined`), but cannot start empty (except from a spread) or lose a key.
//!
//! Inside the class itself (`this.entries`) none of this applies. The calls and the rule
//! against writing them by hand are in `record_call.rs`; key types in `crate::record_keys`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

pub(super) use super::record_call::{record_parts, RecordKey};
use super::setters::{side_effect_free, synth};
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The note on rejected constructions and deletions with a type-parameter key.
const GENERIC_KEY_NOTE: &str = "the key type may be a union of string literals or a string enum, whose records always have every key; build or change the record where its key type is known, or use `Record<string, V>`";

impl FnCx<'_, '_> {
    /// `(K, V)` if `t` is the prelude's `Record<K, V>` and the record syntax applies here (not
    /// inside the class's own methods).
    pub(crate) fn record_args(&self, t: TyId) -> Option<(TyId, TyId)> {
        // A record with named members next to its index signature is that record.
        let t = self.cx.record_view(t).map_or(t, |(base, _)| base);
        let TyKind::Adt(d, args) = self.cx.ty.kind(t) else {
            return None;
        };
        if Some(*d) != self.cx.prelude_adt("Record") || self.owner == Some(*d) {
            return None;
        }
        match args.as_slice() {
            [k, v] => Some((*k, *v)),
            _ => None,
        }
    }

    /// The keys of a closed record (`None`: `K` is `string`, a type parameter or an error).
    pub(crate) fn record_keys(&mut self, k: TyId) -> Option<Vec<String>> {
        self.cx.record_key_names(k)
    }

    /// `new Record<K, V>()`: only open records start empty.
    pub(super) fn check_new_record(&mut self, rec: TyId, span: Span) -> bool {
        let Some((k, _)) = self.record_args(rec) else {
            return true;
        };
        if !self.check_record_key(k, span)
            || self.reject_generic_key(k, "cannot create an empty {R}", span)
        {
            return false;
        }
        if self.record_keys(k).is_some() {
            let kn = self.cx.display(k);
            self.cx.error(
                Diagnostic::error(
                    format!("a `Record<{kn}, ...>` cannot start empty: it always has every key"),
                    span,
                )
                .with_note("write it as an object literal with every key"),
            );
            return false;
        }
        true
    }

    /// Is `k` a valid record key type? Reports at `span` if not.
    pub(crate) fn check_record_key(&mut self, k: TyId, span: Span) -> bool {
        self.cx.check_record_key(k, span, None)
    }

    /// Reports (at `span`) that `what` (`{R}`: the record type) needs a known key type if `k`
    /// mentions a type parameter.
    pub(super) fn reject_generic_key(&mut self, k: TyId, what: &str, span: Span) -> bool {
        if !self.cx.is_generic_key(k) {
            return false;
        }
        let kn = self.cx.display(k);
        self.cx.error(
            Diagnostic::error(
                format!(
                    "{}: the key type `{kn}` is a type parameter",
                    what.replace("{R}", &format!("`Record<{kn}, ...>`"))
                ),
                span,
            )
            .with_note(GENERIC_KEY_NOTE),
        );
        true
    }

    /// `r[k]` / `r.name` (`obj` is the checked record).
    pub(super) fn record_read(
        &mut self,
        obj: hir::Expr,
        key: RecordKey<'_>,
        span: Span,
    ) -> hir::Expr {
        let (k, v) = self
            .record_args(obj.ty)
            .expect("ICE: record read on a non-record");
        let closed = self.record_keys(k).is_some();
        if let (true, RecordKey::Name(id)) = (closed, &key) {
            if !self.record_has_key(k, &id.name, id.span) {
                return self.error_expr(span);
            }
        }
        let method = if closed {
            velt_common::std_key!(record_at)
        } else {
            velt_common::std_key!(record_get)
        };
        if !closed {
            self.f.record_reads.insert(span, v);
        }
        self.record_call_keyed(obj, method, key, &[], span)
    }

    pub(super) fn record_has_key(&mut self, k: TyId, name: &str, span: Span) -> bool {
        let keys = self.record_keys(k).unwrap_or_default();
        if keys.iter().any(|s| s == name) {
            return true;
        }
        let kn = self.cx.display(k);
        self.cx.err(format!("`{kn}` has no key \"{name}\""), span);
        false
    }

    /// `target = value` / `target op= value` (`op` not logical) where `target` is `obj[key]` /
    /// `obj.name` of a record (`obj` checked).
    #[allow(clippy::too_many_arguments)] // target parts + assignment parts
    pub(super) fn record_assign(
        &mut self,
        obj: hir::Expr,
        object: &ast::Expr,
        key: RecordKey<'_>,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (k, v) = self
            .record_args(obj.ty)
            .expect("ICE: record write on a non-record");
        let named = self.record_view_key(obj.ty, &key);
        // An open record's value without a nothing of its own reads as a `V` (`record_present`):
        // a missing number is `NaN` there, as in JavaScript (`r[k] += 1`).
        let named = named || self.open_compound_reads(v);
        if let (Some(bop), None, false) = (op, self.record_keys(k), named) {
            let sym = format!("{}=", super::ops::op_str(bop));
            self.open_record_compound(obj.ty, v, target, &sym, bop, Some(value));
            self.check_args_loose(std::slice::from_ref(value));
            return self.error_expr(span);
        }
        if let RecordKey::Name(id) = &key {
            if self.record_keys(k).is_some() && !self.record_has_key(k, &id.name, id.span) {
                self.check_args_loose(std::slice::from_ref(value));
                return self.error_expr(span);
            }
        }
        if !self.require_mutable(&obj, "assign to a key of") {
            self.check_args_loose(std::slice::from_ref(value));
            return self.error_expr(span);
        }
        let string;
        let value = match op {
            None => {
                string = self.string_key_count(&obj, object, &key, value, span);
                value.clone()
            }
            Some(op) => {
                if let Some(h) = self.record_compound_once(op, target, value, span) {
                    return h;
                }
                if !side_effect_free(object) || !key.side_effect_free() {
                    self.cx.err(
                        "compound assignment to a `Record` key needs a variable receiver and a variable or literal key",
                        target.span,
                    );
                    self.check_args_loose(std::slice::from_ref(value));
                    return self.error_expr(span);
                }
                string = self.string_key_set(&obj, &key, Some(value), span, |cx, name| {
                    let index = ast::ExprKind::Index {
                        object: Box::new(object.clone()),
                        index: Box::new(name.clone()),
                        more: vec![],
                        optional: false,
                    };
                    let (at, name) = (synth(index, span), RecordKey::Index(name));
                    cx.record_assign(obj.clone(), object, name, Some(op), &at, value, span)
                });
                let kind = ast::ExprKind::Binary {
                    op,
                    lhs: Box::new(target.clone()),
                    rhs: Box::new(value.clone()),
                };
                synth(kind, span)
            }
        };
        if let Some(m) = self.record_view_key_ty(obj.ty, &key) {
            // A named member takes a value of its declared type (`r.items = []`, `r.n ??= 7`).
            let h = self.expr(&value, Some(m), Want::Move);
            let present = self.cx.ty.nothing_of(h.ty).is_none() && self.cx.dynamic(h.ty).is_none();
            let h = self.coerce(h, m);
            let set = self.record_set_checked(obj, key, h, span);
            // `r.g = f` holds until the next change.
            self.unnarrow_fields(target);
            if present && self.cx.ty.nothing_of(m).is_some() {
                if let Some(t) = self.field_token(target) {
                    self.narrow(&crate::body::narrow::Fact::NonNull(t));
                }
            }
            return set;
        }
        // A promise stored as the value of a `Record` of promises (`throws::promise_sites`).
        let pushed = self.place_site(&obj).map(|s| (value.span, s));
        let outer = std::mem::replace(&mut self.cx.fn_sites.push, pushed);
        let set = self.record_call_keyed(
            obj,
            velt_common::std_key!(record_set),
            key,
            std::slice::from_ref(&value),
            span,
        );
        self.cx.fn_sites.push = outer;
        // The key holds a value now: `r[k]` reads it until the next change (`key_narrow`).
        self.unnarrow_fields(target);
        if op.is_none() && self.cx.ty.nothing_of(v).is_none() {
            if let Some(t) = self.field_token(target) {
                self.narrow(&crate::body::narrow::Fact::NonNull(t));
            }
        }
        match string {
            Some(string) => self.pick_string_key(string, set),
            None => set,
        }
    }

    /// `r[k]++` / `--r.name` (not used as a value): `r[RECORD_SET](k, r[k] + 1)`.
    pub(super) fn record_update(
        &mut self,
        obj: hir::Expr,
        op: ast::UpdateOp,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        let opname = if op == ast::UpdateOp::Inc { "++" } else { "--" };
        let bop = if op == ast::UpdateOp::Inc {
            ast::BinaryOp::Add
        } else {
            ast::BinaryOp::Sub
        };
        let (_, key) = record_parts(target);
        let named = self.record_view_key(obj.ty, &key);
        if let Some((k, v)) = self.record_args(obj.ty) {
            if self.record_keys(k).is_none() && !named && !self.open_compound_reads(v) {
                self.open_record_compound(obj.ty, v, target, opname, bop, None);
                return self.error_expr(span);
            }
        }
        if as_value {
            self.cx.err(
                format!("`{opname}` on a `Record` key cannot be used as a value"),
                span,
            );
            return self.error_expr(span);
        }
        let one = synth(
            ast::ExprKind::Lit(ast::Lit::Int {
                value: 1,
                suffix: None,
            }),
            span,
        );
        let (object, key) = record_parts(target);
        self.record_assign(obj, object, key, Some(bop), target, &one, span)
    }

    /// `delete operand`: only `delete r[k]` / `delete r.name` on an open record.
    pub(super) fn delete_expr(&mut self, operand: &ast::Expr, span: Span) -> hir::Expr {
        if self.reject_env_delete(operand) {
            return self.error_expr(span);
        }
        let (object, key) = match &operand.kind {
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional: false,
            } if more.is_empty() => (object, RecordKey::Index(index)),
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } => (object, RecordKey::Name(prop)),
            ast::ExprKind::Paren(inner) => return self.delete_expr(inner, span),
            ast::ExprKind::Index { .. } => {
                self.cx.err(
                    "`delete` removes one key: an index with several keys calls an indexer, which deletes nothing",
                    span,
                );
                return self.error_expr(span);
            }
            _ => {
                self.cx.err(
                    "`delete` removes a key from a `Record`: write `delete r[k]`",
                    span,
                );
                return self.error_expr(span);
            }
        };
        if let Some(h) = self.dynamic_delete(object, &key, span) {
            return h;
        }
        if let Some(h) = self.delete_optional(operand, object, &key, span) {
            return h;
        }
        let obj = self.expr(object, None, Want::Borrow);
        // A record in a record (`delete r["a"]["b"]`): what Node says where it is missing.
        let obj = self.record_present(obj, "TypeError: Cannot convert undefined or null to object");
        let Some((k, _)) = self.record_args(obj.ty) else {
            if !self.cx.ty.is_bottom(obj.ty) {
                let tn = self.cx.display(obj.ty);
                self.cx.error(
                    Diagnostic::error(format!("cannot `delete` from a value of type `{tn}`"), span)
                        .with_note("`delete` only removes keys from a `Record<string, V>`"),
                );
            }
            return self.error_expr(span);
        };
        if self.record_keys(k).is_some() {
            let kn = self.cx.display(k);
            self.cx.err(
                format!("cannot `delete` from a `Record<{kn}, ...>`: it always has every key"),
                span,
            );
            return self.error_expr(span);
        }
        if self.reject_generic_key(k, "cannot `delete` from a {R}", span) {
            return self.error_expr(span);
        }
        if !self.require_mutable(&obj, "delete a key of") {
            return self.error_expr(span);
        }
        self.unnarrow_fields(operand);
        self.record_call_keyed(obj, velt_common::std_key!(record_delete), key, &[], span)
    }
}
