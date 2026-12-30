//! `o[s as keyof typeof o]` where `s` may be no key of `o` (#6231). TypeScript takes the
//! assertion and keeps the string, so JavaScript reads `undefined` for a string that names no
//! field. Velt evaluates the key once, as the string it is, and compares it with every key:
//!
//! - a read that finds none is `undefined`: a `V | undefined` with `V` the fields' type, noted as
//!   an open record's read is (`record_present`), so that it is a `V` for the program, and a use
//!   as one throws a `TypeError`;
//! - where a type is made from the read (`key_tests`) it is a `V`, and one that finds none throws
//!   that `TypeError` itself, which names the key;
//! - a write that finds none throws that `TypeError`, since the object can't take a new field;
//!   Node adds one.
//!
//! The names every object inherits (`"toString"`) are no keys here. A key that is no assertion
//! (`k: keyof T`, `Object.keys(o) as (keyof T)[]`) holds one of its literals and is not checked
//! (`literal_keys`): an assertion anywhere else checked it (`literal_union_cast`).

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::literal_union_compare::synthetic;
use super::method_value::{is_path, strip_parens};
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// How the asserted value is made the string it is as a key.
pub(super) enum Source {
    /// It is a `string`.
    Text,
    /// The text of it (`text_of`): an `any`, a `string | undefined`, another union of literals.
    Converted,
}

/// `${e}`: the property key that a value names, whatever `String` is in the program.
pub(super) fn text_of(e: ast::Expr, span: Span) -> ast::Expr {
    let kind = ast::ExprKind::Template {
        quasis: vec![String::new(), String::new()],
        exprs: vec![e],
    };
    synth(kind, span)
}

impl FnCx<'_, '_> {
    /// The value asserted by `index`, an assertion to string literals written as a key that may
    /// not hold, with the literals and the type as it is shown.
    fn cast_key<'e>(
        &mut self,
        index: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, Vec<String>, String)> {
        let ast::ExprKind::Cast { expr: inner, ty } = &strip_parens(index).kind else {
            return None;
        };
        let literal = matches!(strip_parens(inner).kind, ast::ExprKind::Lit(_));
        if super::member::is_as_const(ty) || synthetic(inner) || literal {
            return None;
        }
        let diags = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(diags);
        let keys = self.string_literals(target).filter(|ks| !ks.is_empty())?;
        Some((inner, keys, self.cx.display(target)))
    }

    /// Runs `body` with the keys that `index`, an assertion to string literals written as the
    /// key of `object`, may be, and the string it is; `None` when it is no such assertion, one
    /// that holds, or one of another key type, or `object` can't be read once per key.
    pub(super) fn with_cast_key(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        span: Span,
        body: impl FnOnce(&mut Self, &[String], &ast::Expr, String) -> hir::Expr,
    ) -> Option<hir::Expr> {
        let (inner, keys, of) = self.cast_key(index)?;
        if !super::literal_keys::repeatable(object) {
            return None;
        }
        let t = self.peek_ty(object)?;
        if !keys.iter().all(|k| self.reads_key(object, t, k)) {
            return None;
        }
        // A path's type is known without checking it for good; another value is checked once,
        // and again where the rules for other keys take it.
        let (h, source) = match is_path(inner) {
            true => {
                let from = self.peek_ty(inner)?;
                let source = self.key_source(from, &keys)?;
                (self.expr(inner, None, Want::Move), source)
            }
            false => {
                let mark = Mark::here(self.cx);
                let frames = self.trial_frames();
                let h = self.expr(inner, None, Want::Move);
                let source = match mark.own_failed(self.cx) {
                    true => None,
                    false => self.key_source(h.ty, &keys),
                };
                let Some(source) = source else {
                    mark.rollback(self.cx);
                    self.restore_trial_frames(frames);
                    return None;
                };
                (h, source)
            }
        };
        let at = inner.span;
        Some(match source {
            Source::Text => self.with_temp("<key>", h, at, span, |s, k| body(s, &keys, k, of)),
            Source::Converted => self.with_temp("<value>", h, at, span, |s, v| {
                let text = s.expr(&text_of(v.clone(), at), None, Want::Move);
                s.with_temp("<key>", text, at, span, |s, k| body(s, &keys, k, of))
            }),
        })
    }

    /// `obj[index]` read, `obj` checked (the object of `p?.[s as K]`, a call, an element), by an
    /// asserted key that may be none: `obj` is evaluated once. `Err` for any other read.
    pub(super) fn cast_key_of_value(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let keys = match self.cast_key(index) {
            Some((_, keys, _)) => keys,
            // A key of a literal type, of an object that a missing key would have given.
            None if self.f.key_reads.contains_key(&obj.span) => {
                self.literal_keys(index).unwrap_or_default()
            }
            None => return Err(obj),
        };
        if keys.is_empty() {
            return Err(obj);
        }
        let nothing = self.cx.ty.nothing_of(obj.ty).is_some();
        if nothing || !keys.iter().all(|k| self.has_key(obj.ty, k)) {
            return Err(obj);
        }
        let at = obj.span;
        let kind = ast::ExprKind::Index {
            object: Box::new(synth(ast::ExprKind::This, at)),
            index: Box::new(index.clone()),
            optional: false,
            more: vec![],
        };
        let mut read = synth(kind, span);
        let obj = self.share_if_place(obj);
        Ok(self.with_temp("<object>", obj, at, span, |s, o| {
            if let ast::ExprKind::Index { object, .. } = &mut read.kind {
                **object = o.clone();
            }
            s.expr(&read, exp, Want::Borrow)
        }))
    }

    /// How a value of type `from` asserted to one of `keys` is read as a string; `None` where
    /// it is always one of them, or no string of its own.
    pub(super) fn key_source(&mut self, from: TyId, keys: &[String]) -> Option<Source> {
        if from == self.cx.ty.str_ {
            return Some(Source::Text);
        }
        if self.cx.ty.has_error(from) || self.cx.ty.is_bottom(from) {
            return None;
        }
        if let Some(held) = self.string_literals(from) {
            return (!held.iter().all(|k| keys.contains(k))).then_some(Source::Converted);
        }
        if self.cx.dynamic(from).is_some() {
            return Some(Source::Converted);
        }
        let core = self.cx.ty.core(from).unwrap_or(from);
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        let text = |s: &mut Self, m: TyId| {
            let literal = matches!(s.cx.lit_value(m), Some(hir::LitValue::Str(_)));
            m == s.cx.ty.str_ || m == s.cx.ty.f64 || literal
        };
        (members
            .iter()
            .any(|&m| m == self.cx.ty.str_ || self.cx.lit_value(m).is_some())
            && members.iter().all(|&m| text(self, m)))
        .then_some(Source::Converted)
    }

    /// Is `key` a field of a value of type `t`, or a key of a record with a fixed set of them?
    fn has_key(&mut self, t: TyId, key: &str) -> bool {
        match self.record_args(t) {
            Some((k, _)) => self
                .record_keys(k)
                .is_some_and(|ks| ks.iter().any(|k| k == key)),
            None => self.field_of(t, key).is_some(),
        }
    }

    /// Is `key` one of those of `object` (of type `t`), or a member read as a value: a getter,
    /// a member of an interface or of a type parameter's bound?
    fn reads_key(&mut self, object: &ast::Expr, t: TyId, key: &str) -> bool {
        self.has_key(t, key)
            || self.record_args(t).is_none()
                && self.cx.dynamic(t).is_none()
                && self
                    .trial_type(&super::literal_keys::keyed(object, key, object.span))
                    .is_some()
    }

    /// The field of `keys` that the string `key` names, each one `reads` (of type `v`): for no
    /// key `undefined` where the read is `tested` (a `V | undefined`), else a `TypeError`.
    pub(super) fn cast_key_chain(
        &mut self,
        (keys, key, of): (&[String], &ast::Expr, String),
        (mut reads, v): (Vec<hir::Expr>, TyId),
        tested: bool,
        span: Span,
    ) -> hir::Expr {
        if !tested {
            reads.push(self.no_such_key(key, &of, span));
            return self.key_chain(keys, key, reads, Some(v), span);
        }
        let undefined = self.cx.ty.undefined();
        let ty = self.cx.union_of(&[v, undefined], false, span);
        let miss = synth(ast::ExprKind::Lit(ast::Lit::Undefined), span);
        let miss = self.expr_coerce(&miss, ty, Want::Move);
        let mut reads: Vec<hir::Expr> = (reads.into_iter()).map(|h| self.coerce(h, ty)).collect();
        reads.push(miss);
        self.f.record_reads.insert(span, v);
        self.f.key_reads.insert(span, of.into());
        self.key_chain(keys, key, reads, Some(ty), span)
    }

    /// `throw new TypeError(…)`: the string `key` is no key of the type shown as `of`.
    pub(super) fn no_such_key(&mut self, key: &ast::Expr, of: &str, span: Span) -> hir::Expr {
        let text = ast::ExprKind::Template {
            quasis: vec![
                "type assertion failed: \"".to_string(),
                format!("\" is not of type `{of}`"),
            ],
            exprs: vec![key.clone()],
        };
        self.type_error_fault(synth(text, span), span)
    }

    /// `throw new TypeError(msg)` of a check of Velt's own: a `catch` of this function takes it,
    /// and it is in no function's error type (`catch_any`), as a failed conversion's is, so a
    /// callback that may not throw can hold the check.
    pub(super) fn type_error_fault(&mut self, mut msg: ast::Expr, span: Span) -> hir::Expr {
        without_class(&mut msg);
        let name = ast::Ident {
            name: "TypeError".to_string(),
            span,
        };
        let class = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![name],
                args: vec![],
            },
            span,
        };
        let args = vec![msg];
        let error = synth(
            ast::ExprKind::New {
                class: Box::new(class),
                args,
            },
            span,
        );
        let error = self.expr(&error, None, Want::Move);
        self.note_cast_fault();
        self.f.fault_throws.insert(span);
        let never = self.cx.ty.never;
        self.mk(hir::ExprKind::Throw(Box::new(error)), never, span)
    }

    /// `h` (of type `V | undefined`), a tested read by an asserted key or of a local declared from
    /// one, as its `V`: a missing one throws a `TypeError` with the message `msg`, or one that
    /// names the key's type. `Err` for any other value.
    pub(super) fn key_read_present(
        &mut self,
        h: hir::Expr,
        msg: Option<&ast::Expr>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(of) = self.f.key_reads.get(&h.span).cloned() else {
            return Err(h);
        };
        let text = || format!("type assertion failed: the key is not of type `{of}`");
        let msg = (msg.cloned())
            .unwrap_or_else(|| synth(ast::ExprKind::Lit(ast::Lit::Str(text())), span));
        let throw = self.type_error_fault(msg, span);
        Ok(self.present_match(h, |_, v| v, throw, span))
    }
}

/// `msg` without the name of its class, which the error has already (`TypeError: …`).
fn without_class(msg: &mut ast::Expr) {
    let text = match &mut msg.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => s,
        ast::ExprKind::Template { quasis, .. } => &mut quasis[0],
        _ => return,
    };
    if let Some(rest) = text.strip_prefix("TypeError: ") {
        *text = rest.to_string();
    }
}
