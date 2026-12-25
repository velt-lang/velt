//! Thrown values that are not errors (#7066): in a program every error is an `Error`.
//!
//! - `throw x` of a type that is no `Error` is refused in a `.velt` file, with the way to write it.
//!   In a `.ts` file, and where the type is `any` or `unknown`, it throws `thrownError(x)`
//!   (std/lang/hooks/thrown.velt): `x` when it is an `Error`, else a `ThrownValue` that holds it.
//! - A plain `catch (e)` in a `.velt` file gives `e` the type `Error`. With `e: unknown` or `e: any`,
//!   and in a `.ts` file, `e` is the thrown value: `const e: unknown = <caught>`.
//! - An `Error` that becomes an `unknown` or `any` is the value it holds (`thrownInside`), so a
//!   promise's handler or a function that takes an `unknown` gets the value too.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Do these rules hold for the code being checked? Std's own code writes what it throws.
    pub(super) fn error_rules(&self) -> bool {
        crate::throws::common::common().rules && !self.cx.scopes[self.module].is_std
    }

    /// The type `Error`.
    fn error_ty(&mut self) -> Option<TyId> {
        let d = self.cx.prelude_adt("Error")?;
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// The value `throw h` throws: `h` when it is an error, else the error that carries it.
    pub(super) fn thrown_value(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        if !self.error_rules() || h.ty == self.cx.ty.never || self.is_error(h.ty) {
            return h;
        }
        let dynamic = self.cx.dynamic(h.ty).is_some();
        let ts = self.cx.modules[self.module].ast.typescript;
        // A type parameter, or a union with a dynamic member, says no more than `unknown` does.
        if !dynamic && !ts && !self.cx.mentions_params(h.ty) {
            let t = self.cx.display(h.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("only an `Error` can be thrown, not a `{t}`"),
                    h.span,
                )
                .with_note(
                    "write `throw new Error(...)`, or a class of your own that extends `Error`",
                ),
            );
            return h;
        }
        let Some(any) = self.cx.any_type() else {
            return h;
        };
        let h = self.coerce(h, any);
        self.std_call(&HOOKS[ix::thrown_error], h, span)
    }

    /// The note of a member `name` that `Error` (`t`) doesn't have: a caught error is an `Error`, whose
    /// class a test tells.
    pub(super) fn error_member_note(&mut self, t: TyId, name: &str) -> Option<String> {
        if !self.error_rules() || Some(t) != self.error_ty() {
            return None;
        }
        let class = (self.cx.adt_defs().iter().copied())
            .filter(|&d| {
                let ty = self
                    .cx
                    .adt(d)
                    .filter(|a| a.fields.iter().any(|f| f.name == name));
                ty.is_some() && self.extends_error(d)
            })
            .find_map(|d| self.cx.adt(d).map(|a| a.name.clone()));
        let class = class.unwrap_or_else(|| "MyError".into());
        Some(format!(
            "a caught error is an `Error`: test its class before reading more, `if (e instanceof {class})`"
        ))
    }

    /// Is `t` the class `Error` itself, where a caught error is one?
    pub(super) fn is_plain_error(&mut self, t: TyId) -> bool {
        self.error_rules() && Some(t) == self.error_ty()
    }

    /// Does class `d` extend `Error`?
    fn extends_error(&self, d: hir::DefId) -> bool {
        let error = self.cx.prelude_adt("Error");
        error.is_some_and(|e| d != e && self.cx.class_extends(d, e))
    }

    /// Is every value of type `t` an `Error`?
    fn is_error(&mut self, t: TyId) -> bool {
        match self.cx.union_members(t) {
            Some(ms) => ms.into_iter().all(|m| self.is_error_class(m)),
            None => self.is_error_class(t),
        }
    }

    /// The type a `catch` clause gives its variable when it isn't `Error`: `any` or `unknown`.
    pub(super) fn catches_value(&mut self, pat: &ast::Pattern) -> Option<ast::TypeExpr> {
        let any = self.cx.modules[self.module].ast.value_catch(pat.span)?;
        let name = if any { "any" } else { "unknown" };
        Some(ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ast::Ident {
                    name: name.into(),
                    span: pat.span,
                }],
                args: vec![],
            },
            span: pat.span,
        })
    }

    /// `h`, an `Error` that is expected as the `any` or `unknown` type `exp`: the value it stands
    /// for. `Err` gives any other `h` back.
    pub(super) fn thrown_inside(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.error_rules() || self.cx.dynamic(exp).is_none() || Some(h.ty) != self.error_ty() {
            return Err(h);
        }
        // `new Error(...)` is none.
        if matches!(h.kind, H::New { .. }) {
            return Err(h);
        }
        let span = h.span;
        let v = self.std_call(&HOOKS[ix::thrown_inside], h, span);
        match v.ty == exp {
            true => Ok(v),
            false => self.try_coerce(v, exp),
        }
    }
}
