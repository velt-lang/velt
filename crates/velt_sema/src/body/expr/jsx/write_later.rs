//! An intrinsic element that is a value, between a component's tags or in a variable, where the
//! runtime takes markup (`jsxWriteMarkup`): `jsxWritten((out) => …)` with a function that writes the
//! element. Everything in it is evaluated where the element stands, in the order of the source, as
//! for `jsx(…)`: attributes, children, and the elements of components, conditions and lists. Only the
//! writing waits, of what was evaluated, which the function holds.

use velt_common::Span;
use velt_syntax::ast;

use super::component::synthetic;
use super::key::is_key;
use super::provider::Provider;
use super::write::{ident, Writer, Writing};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, DefId, ExprKind as H, StmtKind as S};

/// One thing that such a function writes.
#[derive(Clone)]
pub(crate) enum Later {
    /// Markup known at compile time.
    Markup(String, Span),
    /// A call of the runtime's function `name` with these values after the output.
    Call {
        d: DefId,
        name: String,
        args: Vec<Held>,
        span: Span,
    },
    /// This call, by name, of a component that writes.
    Component(ast::Expr),
}

/// A value that was evaluated before.
#[derive(Clone)]
pub(crate) enum Held {
    Lit(hir::Expr),
    /// In this variable.
    Var(String, Span),
}

impl FnCx<'_, '_> {
    /// `<tag …>…</tag>` as `jsxWritten((out) => …)`; `None` (nothing checked) where the runtime's `jsx`
    /// makes it: one that is no markup (`precompile`), or whose `key` nothing would get.
    pub(super) fn written_later(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        tag: &str,
        tag_span: Span,
    ) -> Option<hir::Expr> {
        let w = p.writer?;
        // (An editor asks what each name is: every element is checked one way for it.)
        if w.markup().is_none() || self.cx.recording() {
            return None;
        }
        if w.key.is_none() && el.attrs.iter().any(is_key) {
            return None;
        }
        let mut t = Writing::new(p, w);
        t.later = Some(vec![]);
        if !self.write_intrinsic(&mut t, el, tag, tag_span) {
            return None;
        }
        self.end_markup(&mut t, el.span);
        let parts = t.later.take().unwrap_or_default();
        let call = self.written_by_parts(&w, p, parts, el.span);
        Some(self.with_lets(t.stmts, call))
    }

    /// `jsxWritten((out) => …)` with a function that writes `parts`.
    pub(super) fn written_by_parts(
        &mut self,
        w: &Writer,
        p: &Provider,
        parts: Vec<Later>,
        span: Span,
    ) -> hir::Expr {
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(synthetic(
                ast::ExprKind::Lit(ast::Lit::Null),
                span,
            ))),
            is_async: false,
        };
        let holds = parts.iter().any(Later::holds);
        let ty = self.cx.fn_info(w.written).params.first().map(|p| p.ty);
        self.jsx_later = Some(parts);
        let h = self.closure(&synthetic(arrow, span), ty, true);
        self.jsx_later = None;
        if let (H::Closure(c), true) = (&h.kind, holds) {
            // It may be written again.
            self.cx.fn_info_mut(*c).soft_moves.push(span);
        }
        self.jsx_call(p, w.written, "jsxWritten", vec![h], span)
    }

    /// [`Self::write_call`] of an element that is a value: its arguments are evaluated now.
    pub(super) fn write_call_later(
        &mut self,
        t: &mut Writing<'_>,
        d: DefId,
        name: &str,
        args: Vec<hir::Expr>,
        span: Span,
    ) {
        let args = (args.into_iter())
            .map(|h| match h.kind {
                H::Lit(_) => Held::Lit(h),
                _ => self.held_part(h, &mut t.stmts),
            })
            .collect();
        let name = name.to_string();
        if let Some(later) = &mut t.later {
            later.push(Later::Call {
                d,
                name,
                args,
                span,
            });
        }
    }

    /// The `key` of `el`, an element that is a value: evaluated after the children, as in
    /// `jsx(…, key)`, and written before the element.
    pub(super) fn write_key_later(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        let Some(key) = el.attrs.iter().find(|a| is_key(a)) else {
            return;
        };
        let (Some(d), ast::JsxAttr::Named { value, span, .. }) = (t.w.key, key) else {
            return;
        };
        if t.later.is_none() {
            return;
        }
        let (h, _) = self.attr_value(t.p, value, None, *span);
        self.write_call(t, d, "jsxWriteKey", vec![h], *span);
        if let (Some(later), Some(at)) = (&mut t.later, t.keys.pop()) {
            later[at..].rotate_right(1);
        }
    }

    /// `h` in a variable, declared in `lets`, that no source can name.
    pub(super) fn held_part(&mut self, h: hir::Expr, lets: &mut Vec<hir::Stmt>) -> Held {
        // (A field keeps what it holds. A move out of it is a write to it for all that reads that field
        // anywhere: a text read from one would be copied for a call that only reads it.)
        let h = match h.kind {
            H::Local(..) => h,
            _ => self.share_if_place(h),
        };
        let span = h.span;
        let name = ast::Ident {
            name: self.made_up_name("part"),
            span,
        };
        let local = self.declare_local_mut(&name, h.ty, LocalKind::Let, false);
        let init = Some(h);
        lets.push(hir::Stmt {
            kind: S::Let { local, init },
            span,
        });
        Held::Var(name.name, span)
    }

    /// The body of such a function.
    pub(super) fn write_parts(
        &mut self,
        mut t: Writing<'_>,
        parts: Vec<Later>,
        span: Span,
    ) -> hir::Expr {
        for part in parts {
            match part {
                Later::Component(call) => {
                    self.end_markup(&mut t, call.span);
                    let h = self.expr_stmt(&call);
                    t.run(h);
                }
                Later::Markup(s, span) => {
                    t.markup = s;
                    self.end_markup(&mut t, span);
                }
                Later::Call {
                    d,
                    name,
                    args,
                    span,
                } => {
                    let args = (args.into_iter())
                        .map(|a| match a {
                            Held::Lit(h) => h,
                            Held::Var(name, span) => {
                                self.expr(&ident(&name, span), None, Want::Borrow)
                            }
                        })
                        .collect();
                    self.write_call(&mut t, d, &name, args, span);
                }
            }
        }
        let unit = self.unit_expr(span);
        self.with_lets(t.stmts, unit)
    }
}

impl Later {
    fn holds(&self) -> bool {
        match self {
            Later::Markup(..) => false,
            Later::Component(_) => true,
            Later::Call { args, .. } => args.iter().any(|a| matches!(a, Held::Var(..))),
        }
    }
}
