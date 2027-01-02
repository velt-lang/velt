//! Tests of a `JsonValue` (#6589): in JavaScript what `JSON.parse` gives is the value itself, so
//! `typeof v`, `v == null`, `v === w` and arithmetic ask the `any` the value converts to, which is
//! the primitive it holds (velt_vir `any_json_value.rs`). A `JsonValue | null` (`v.get("k")`) is
//! `null` both for a missing member and for one that holds `null`, as `o.k == null` is in
//! JavaScript; `has` tells them apart. std's own code tests its `JsonValue | null` as it is
//! written: `null` is an absent value there.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Nothing, PatKind, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// In the program's code, is `t` `JsonValue` itself?
    pub(super) fn is_json_valued(&self, t: TyId) -> bool {
        !self.cx.scopes[self.module].is_std
            && !self.cx.is_generated_module(self.module)
            && matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if self.cx.is_json_value(*d))
    }

    /// In the program's code (not std's, nor what its generators wrote), is `t` `JsonValue`, or a
    /// nullable or a union with it?
    pub(crate) fn json_valued(&mut self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.is_json_valued(core)
            || (self.cx.union_members(core))
                .is_some_and(|ms| ms.into_iter().any(|m| self.is_json_valued(m)))
    }

    /// `h`, as the `any` it converts to where it may be a `JsonValue`.
    pub(crate) fn json_value_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.json_valued(h.ty) {
            return h;
        }
        let Some(any) = self.any_ty() else {
            return h;
        };
        let h = self.share_if_place(h);
        self.coerce(h, any)
    }

    /// `s == null` / `s === undefined` (`word`, `strict`; `is_eq` false: `!=`) where `s` is a
    /// `JsonValue` or a nullable one: whether it is a nothing or holds `null`, asked of the value
    /// itself, with no `any` made. `Err`: the operand to compare as any other, a union with a
    /// `JsonValue` in it as an `any`.
    pub(super) fn json_null_compare(
        &mut self,
        s: hir::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> Result<hir::Expr, Box<hir::Expr>> {
        let core = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        if !self.is_json_valued(core) {
            return Err(Box::new(self.json_value_as_any(s)));
        }
        // A `JsonValue` never holds `undefined`: the nullable's own test.
        if strict && word == "undefined" {
            return Err(Box::new(s));
        }
        let is_null = ast::Ident {
            name: "isNull".into(),
            span,
        };
        let holds = match self.cx.ty.nothing_of(s.ty) {
            None => self.method_call_on(s, &is_null, &[], &[], None, span),
            Some(Nothing::Both) => return Err(Box::new(self.json_value_as_any(s))),
            Some(n) => {
                let (l, mode) = self.option_binding(&s, core, "<json>", false);
                let value = self.mk(H::Local(l, UseMode::Borrow), core, span);
                let holds = self.method_call_on(value, &is_null, &[], &[], None, span);
                let nothing = self.bool_lit(!strict || n.has_null(), span);
                let some = self.pat(PatKind::Binding(l, mode), core, span);
                let (guard, rest) = self.present_guard(s.ty, l, core, span);
                let arms = vec![
                    hir::Arm {
                        pat: self.present_pat(some, s.ty, span),
                        guard: guard.map(Box::new),
                        body: holds,
                    },
                    hir::Arm {
                        pat: rest,
                        guard: None,
                        body: nothing,
                    },
                ];
                let kind = H::Match {
                    scrutinee: Box::new(s),
                    arms,
                };
                self.mk(kind, self.cx.ty.bool_, span)
            }
        };
        Ok(self.negated(holds, !is_eq, span))
    }

    /// The left side `h` of `??`, or the object of `?.`: a `JsonValue`, a nullable one or a union's
    /// that holds `null` is `null`.
    pub(super) fn json_value_or_null(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.json_valued(h.ty) {
            return h;
        }
        let (from, span) = (h.ty, h.span);
        let to = match self.cx.ty.nothing_of(from) {
            Some(_) => from,
            None => self.cx.ty.option_of(from, Nothing::Null),
        };
        let init = self.share_if_place(h);
        let tmp = self.new_local("<json>", from, false, span, LocalKind::Temp);
        let read = self.mk(H::Local(tmp, UseMode::Borrow), from, span);
        let nil = match self.json_null_compare(read, "null", false, true, span) {
            Ok(h) => h,
            Err(any) => self.dynamic_null_compare(*any, "null", false, true, span),
        };
        let none = self.mk(H::Lit(hir::Lit::Null), to, span);
        let value = self.mk(H::Local(tmp, UseMode::Move), from, span);
        let value = self.coerce(value, to);
        let kind = H::If {
            cond: Box::new(nil),
            then: Box::new(none),
            els: Box::new(value),
        };
        let result = self.mk(kind, to, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: tmp,
                    init: Some(init),
                },
                span,
            }],
            value: Some(Box::new(result)),
            span,
        };
        self.mk(H::Block(block), to, span)
    }

    /// The object `s` of a link `?.` of the chain at `span`: `null` where `== null` is true, for a
    /// `JsonValue` that holds JSON's too.
    pub(super) fn json_chain_object(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        if self.cx.ty.nothing_of(s.ty).is_none() && self.json_valued(s.ty) {
            self.f.json_chains.push(span);
        }
        self.json_value_or_null(s)
    }

    /// The call `e` is `v?.isNull()` (`link`: its `v?.isNull`) of a `JsonValue`, `object` of type `t`:
    /// a warning, as `?.` skips the `null` it asks about.
    pub(super) fn warn_json_is_null(
        &mut self,
        e: &ast::Expr,
        link: &ast::Expr,
        object: &ast::Expr,
        t: TyId,
    ) {
        let (ast::ExprKind::Call { callee, args, .. }, ast::ExprKind::Member { prop, .. }) =
            (&e.kind, &link.kind)
        else {
            return;
        };
        let core = self.cx.ty.core(t).unwrap_or(t);
        let asks = callee.span == link.span && prop.name == "isNull" && args.is_empty();
        if !asks || !self.is_json_valued(core) {
            return;
        }
        let v = match &object.kind {
            ast::ExprKind::Ident(id) => id.name.as_str(),
            _ => "v",
        };
        let msg = format!("`{v}?.isNull()` is never true: `?.` already skips `null`");
        let known = |d: &velt_common::Diagnostic| {
            d.message == msg && d.labels.first().map(|l| l.span) == Some(e.span)
        };
        if self.cx.diags.iter().any(known) {
            return;
        }
        let write = match self.cx.ty.nothing_of(t) {
            None => format!("write `{v} === null` or `{v}.isNull()`"),
            Some(_) => format!("write `{v} === null`, or `{v}!.isNull()` where there is a value"),
        };
        self.cx
            .error(velt_common::Diagnostic::warning(msg, e.span).with_note(write));
    }

    /// `v?.m()` with `v` a `JsonValue` where a type without `undefined` is expected: says that JSON's
    /// `null` is why. False when `found` is no such chain.
    pub(super) fn json_chain_error(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        if !self.f.json_chains.contains(&found.span) {
            return false;
        }
        let (e, f) = (self.cx.display(expected), self.cx.display(found.ty));
        self.cx.error(
            velt_common::Diagnostic::error("mismatched types", found.span)
                .with_note(format!("expected {e}, found {f}"))
                .with_note("a `JsonValue` may hold JSON's `null`, and `?.` gives `undefined` for it; write `v.m()` where the value answers for itself, or a default: `v?.m() ?? …`"),
        );
        true
    }

    /// The operands of `op`, a `JsonValue` as its `any`. Text (`"v: " + v`) is the value's as it is.
    pub(super) fn json_value_operands(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
    ) -> (hir::Expr, hir::Expr) {
        let text = |s: &Self, t: TyId| op == ast::BinaryOp::Add && s.cx.string_like(t);
        if text(self, l.ty) || text(self, r.ty) {
            return (l, r);
        }
        (self.json_value_as_any(l), self.json_value_as_any(r))
    }
}
