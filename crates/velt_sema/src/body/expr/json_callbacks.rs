//! `JSON.parse(text, reviver)`, and the callbacks that get each value as a `JsonValue`, written in
//! place (`JSON.stringify(v, (k, v: JsonValue) => …)`, `value.revive(…)`): the value parameter must
//! be written `v: JsonValue`. Typed from context it would be a `JsonValue` too, and code testing it
//! as a JavaScript value (`typeof v === "number"`) would compile and quietly do less than in
//! Node; written out, the type says what the callback gets.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyKind};

impl FnCx<'_, '_> {
    /// Does the annotation `t` name the prelude's `JsonValue`, however it is written (`JsonValue`,
    /// velt/encoding/json's `Value`, a local alias)? Its own errors are left to the parameter's check.
    fn names_json_value(&mut self, t: &ast::TypeExpr) -> bool {
        let errors = self.cx.diags.len();
        let env = self.env.clone();
        let ty = self.cx.resolve_type(t, &env);
        self.cx.diags.truncate(errors);
        matches!(self.cx.ty.kind(ty), TyKind::Adt(d, _) if self.cx.is_json_value(*d))
    }

    /// Does the annotation `t` resolve to `any` or `unknown`? Its own errors are left to the
    /// parameter's check.
    pub(super) fn names_dynamic(&mut self, t: &ast::TypeExpr) -> bool {
        let errors = self.cx.diags.len();
        let env = self.env.clone();
        let ty = self.cx.resolve_type(t, &env);
        self.cx.diags.truncate(errors);
        matches!(self.cx.dynamic(ty), Some(Dynamic::Any | Dynamic::Unknown))
    }

    /// `a` as the callback of `what` (`` `JSON.stringify` `` or `` `JsonValue.revive` ``): `None`
    /// when `a` is no arrow or function expression, or (`dynamic`) one whose value parameter is
    /// written `any` or `unknown` (checked as any function value is); `Some(true)` when its value
    /// parameter is written `JsonValue` (or it takes none), and `Some(false)` when it is not,
    /// reported.
    pub(super) fn json_callback_typed(
        &mut self,
        a: &ast::Expr,
        what: &str,
        dynamic: bool,
    ) -> Option<bool> {
        let value = match &a.kind {
            ast::ExprKind::Arrow { params, .. } => {
                params.get(1).map(|p| (p.name.clone(), p.ty.clone()))
            }
            ast::ExprKind::Function(f) => f
                .sig
                .params
                .get(1)
                .map(|p| (p.name.clone(), Some(Box::new(p.ty.clone())))),
            _ => return None,
        };
        let Some((name, ty)) = value else {
            return Some(true);
        };
        if ty.as_ref().is_some_and(|t| self.names_json_value(t)) {
            return Some(true);
        }
        if dynamic && ty.as_ref().is_some_and(|t| self.names_dynamic(t)) {
            return None;
        }
        let v = &name.name;
        self.cx.error(
            Diagnostic::error(
                format!("the value parameter of a callback of {what} must be written `{v}: JsonValue` (#924)"),
                name.span,
            )
            .with_note("the callback gets each value as a `JsonValue`, not as a JavaScript value: `typeof`, arithmetic and comparisons on it would not do what they do in Node until `any` has its JavaScript meaning (#924)")
            .with_note(format!("write `(key, {v}: JsonValue) => …` and read the value with `{v}.isNumber()`, `{v}.asNumber()` and the other `JsonValue` methods")),
        );
        Some(false)
    }

    /// `JSON.parse(text, reviver)`: a call of the hook that gives the reviver each value as an
    /// `any`; `None` when the second argument is no function (it is the options then).
    pub(super) fn json_parse_reviver(
        &mut self,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let a = strip_parens(&args[1]);
        let hook = match &a.kind {
            ast::ExprKind::Arrow { .. } => ix::json_parse_revived,
            _ => {
                // Checked again below, with the reviver's type for what it leaves out.
                let errors = self.cx.diags.len();
                let ty = self.expr(a, None, Want::Borrow).ty;
                self.cx.diags.truncate(errors);
                match self.cx.ty.kind(ty) {
                    TyKind::FnPtr { .. } | TyKind::Closure(_) => ix::json_parse_revived,
                    _ if matches!(self.cx.dynamic(ty), Some(Dynamic::Function)) => {
                        ix::json_parse_revived_this
                    }
                    _ if matches!(a.kind, ast::ExprKind::Function(_)) => ix::json_parse_revived,
                    _ => return None,
                }
            }
        };
        // One that takes a `JsonValue` belongs to `revive`: these get the values themselves.
        if self.takes_json_value(a) {
            self.cx.error(
                Diagnostic::error(
                    "the reviver of `JSON.parse` gets each value itself, not a `JsonValue`",
                    a.span,
                )
                .with_note("write its value parameter `any` (or leave the type out), or parse the document as a `JsonValue` and revive that: `JSON.parseValue(text).revive((key: string, v: JsonValue) => …)`"),
            );
            return Some(self.error_expr(span));
        }
        let Some(def) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return Some(self.error_expr(span));
        };
        let c = self.fn_callable(def, "`JSON.parse`".to_string(), span);
        let slots = vec![None; c.slot_names.len()];
        let ck = self.check_call(&c, slots, args, None, span);
        let value = self.def_call(def, ck, span);
        Some(match type_args {
            [t] => {
                let env = self.env.clone();
                let ty = self.cx.resolve_type(t, &env);
                self.coerce(value, ty)
            }
            _ => value,
        })
    }

    /// Is `a` a function written in place whose value parameter is written `JsonValue`?
    fn takes_json_value(&mut self, a: &ast::Expr) -> bool {
        let ty = match &a.kind {
            ast::ExprKind::Arrow { params, .. } => params.get(1).and_then(|p| p.ty.clone()),
            ast::ExprKind::Function(f) => f.sig.params.get(1).map(|p| p.ty.clone()).map(Box::new),
            _ => None,
        };
        ty.is_some_and(|t| self.names_json_value(&t))
    }
}
