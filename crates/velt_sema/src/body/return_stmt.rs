//! `return` statements.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::stmt_shapes::void_op;
use super::{FnCx, Want};
use crate::any::Dynamic;
use crate::hir::{self, StmtKind as S};

impl FnCx<'_, '_> {
    pub(super) fn return_stmt(
        &mut self,
        e: Option<&ast::Expr>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.f.has_return = true;
        if self.f.before_super {
            self.cx.error(
                Diagnostic::error(
                    "a constructor cannot `return` before it calls `super(...)`",
                    span,
                )
                .with_note("a derived class's constructor calls `super(...)` on every path"),
            );
        }
        if let (Some(e), Some(_)) = (e, self.f.yield_ty) {
            self.cx.error(
                Diagnostic::error("a generator cannot return a value", e.span).with_note(
                    "TypeScript allows this (the value becomes the `value` of the result with `done: true`); Velt doesn't because a finished `IteratorResult` carries no value; write `yield value;` before `return;` to produce a last value",
                ),
            );
            self.expr(e, None, Want::Move);
            Self::push(out, S::Return(None), span);
            return;
        }
        if let Some(h) = e.and_then(|e| self.written_result(e)) {
            Self::push(out, S::Expr(h), span);
            Self::push(out, S::Return(None), span);
            return;
        }
        let Some(ret) = self.f.ret else {
            let h = self.infer_return(e, span);
            if let Some(h) = &h {
                self.note_caught_return(h);
            }
            Self::push(out, S::Return(h), span);
            return;
        };
        match e {
            // `return;` in a `never` function is an error too, as in TypeScript (TS2322): its
            // callers take it as never returning.
            None => {
                if let Some(value) = self.bare_return_value(ret, span) {
                    return Self::push(out, S::Return(Some(value)), span);
                }
                // `undefined` as well where the result is `any` or `unknown` (also one its context
                // gives, of a `(e) => unknown`).
                if matches!(self.cx.dynamic(ret), Some(Dynamic::Any | Dynamic::Unknown)) {
                    let value = self.undefined_as(ret, span);
                    return Self::push(out, S::Return(Some(value)), span);
                }
                if ret != self.cx.ty.unit && ret != self.cx.ty.error {
                    let rn = self.cx.display(ret);
                    self.cx.error(
                        Diagnostic::error("mismatched types", span)
                            .with_note(format!("expected {rn}, found void")),
                    );
                }
                Self::push(out, S::Return(None), span);
            }
            // `return undefined;` in a `void` function is `return;`, as in TypeScript.
            Some(e)
                if ret == self.cx.ty.unit
                    && crate::body::narrow::nothing_word(e) == Some("undefined") =>
            {
                Self::push(out, S::Return(None), span);
            }
            // `return void e;` (also an arrow body `(): void => void e`) in a `void` function
            // is `e;` then `return;`, as in TypeScript.
            Some(e) if ret == self.cx.ty.unit && void_op(e).is_some() => {
                let h = self.expr_stmt(void_op(e).unwrap_or(e));
                Self::push(out, S::Expr(h), span);
                Self::push(out, S::Return(None), span);
            }
            // `return value;` in an arrow whose `void` result comes from its expected type.
            Some(e) if self.f.discards_value => {
                let h = self.expr_stmt(e);
                self.note_dropped(h.ty);
                Self::push(out, S::Expr(h), span);
                Self::push(out, S::Return(None), span);
            }
            // A TypeScript-form overload signature returning its implementation's result.
            Some(e) if self.signature_body().is_some() => {
                let h = self.signature_result(e, ret);
                Self::push(out, S::Return(Some(h)), span);
            }
            Some(e) => {
                let h = self.returned_checked(e, ret);
                if std::mem::take(&mut self.f.adopt_stmt) {
                    // A promise to adopt: stored, then the scopes are left (`async_returned`).
                    Self::push(out, S::Expr(h), span);
                    return;
                }
                self.check_this_return(&h, ret, e.span);
                Self::push(out, S::Return(Some(h)), span);
            }
        }
    }
}
