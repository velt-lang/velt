//! `x[Symbol.dispose]()` through an interface with the method, also as the cleanup of
//! `using x: I` (`body/using.rs`). An instance of a class with the drop hook is disposed of as one
//! named by its class is (`dispose_call.rs`), so its last drop doesn't run the hook again; for any
//! other value (an object literal) the method is called:
//!
//! ```text
//! { const t = x; if (t instanceof C) t[Symbol.dispose](); else if … else <call of the method> }
//! ```
//!
//! A generic class with the hook can't be told here (its type arguments aren't known), so a program
//! that has one implement the interface is refused.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, ExprKind as E};

use crate::body::consume::Synth;
use crate::body::FnCx;
use crate::collect::DISPOSE;
use crate::hir::{self, AdtKind, DefId, ExprKind as H};

impl FnCx<'_, '_> {
    /// `recv[Symbol.dispose](args)` with `recv` of interface `iface`.
    pub(super) fn iface_dispose(
        &mut self,
        recv: hir::Expr,
        iface: DefId,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        // After an `await using`'s `[Symbol.asyncDispose]()`: `dispose_call.rs` `drop_disposed` for
        // an instance of a class with the hook, nothing for another value.
        let drop = self.f.iface_drops.contains(&span);
        let cleanup = drop || self.f.iface_disposes.contains(&span);
        if !cleanup && self.disposed_by_using(&recv, span) {
            return self.error_expr(span);
        }
        let raw = Span {
            hi: span.hi + 1,
            ..span
        };
        // An interface without the method, a call with arguments, or the last branch below.
        let has =
            (self.cx.iface(iface)).is_some_and(|i| i.methods.iter().any(|m| m.name == DISPOSE));
        let last = self.f.iface_dispose_calls.contains(&span);
        let classes = match (has || drop) && args.is_empty() && !last {
            true => self.hook_classes(iface),
            false => vec![],
        };
        if classes.is_empty() {
            return self.dispose_method(recv, args, span);
        }
        for &d in &classes {
            let Some(a) = self.cx.adt(d).filter(|a| a.generics.len() > 0) else {
                continue;
            };
            let msg = format!("`[Symbol.dispose]()` through an interface that the generic class `{}` implements is not supported yet", a.name);
            self.cx.error(Diagnostic::error(msg, span).with_note(
                "its drop would run the hook a second time: dispose of it where its class is known",
            ));
            return self.error_expr(span);
        }
        self.f.iface_dispose_calls.push(raw);
        self.push_scope();
        let syn = Synth::new(span, self.f.locals.len());
        let mut stmts = vec![];
        let name = format!("<disposable@{}>", self.f.locals.len());
        let value = self.share_if_place(recv);
        self.hidden_local(syn.ident(&name), value, false, &mut stmts);
        let call = |at: Span| {
            let e = |kind| ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind,
                span: at,
            };
            let ident = |name: &str| ast::Ident {
                name: name.to_string(),
                span: at,
            };
            let method = e(E::Member {
                object: Box::new(e(E::Ident(ident(&name)))),
                prop: ident(DISPOSE),
                optional: false,
            });
            syn.expr_stmt(e(E::Call {
                callee: Box::new(method),
                type_args: vec![],
                args: vec![],
                optional: false,
            }))
        };
        let mut chain = match drop {
            true => syn.stmt(ast::StmtKind::Block(syn.block(vec![]))),
            false => call(raw),
        };
        for d in classes.into_iter().rev() {
            let test = syn.expr(E::InstanceOf {
                expr: Box::new(syn.name(&name)),
                ty: Box::new(syn.named_type(&format!("{}{}", crate::generated::CLASS, d.0))),
            });
            chain = syn.stmt(ast::StmtKind::If {
                cond: Box::new(test),
                then: syn.block(vec![call(span)]),
                els: Some(Box::new(chain)),
            });
        }
        self.stmt(&chain, &mut stmts);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        let unit = self.cx.ty.unit;
        self.mk(H::Block(block), unit, span)
    }

    /// The call of the interface's method itself.
    fn dispose_method(&mut self, recv: hir::Expr, args: &[ast::Expr], span: Span) -> hir::Expr {
        let prop = ast::Ident {
            name: DISPOSE.to_string(),
            span,
        };
        let outer = std::mem::replace(&mut self.f.using_hook, true);
        let h = self.method_call_at(recv, &prop, &[], args, None, span, false);
        self.f.using_hook = outer;
        h
    }

    /// The classes with the drop hook that implement `iface`, without those that extend one of
    /// them, whose hook the call on the base class runs.
    pub(in crate::body) fn hook_classes(&mut self, iface: DefId) -> Vec<DefId> {
        let all: Vec<DefId> = self.cx.adt_defs().iter().copied().collect();
        let mut out: Vec<DefId> = vec![];
        for d in all {
            let class = |s: &Self| s.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class);
            if class(self) && self.has_hook(d) && self.implements(d, iface) {
                out.push(d);
            }
        }
        let below = |d: DefId, cx: &crate::ctx::Ctx| {
            (out.iter()).any(|&b| b != d && cx.class_extends(d, b))
        };
        out.iter()
            .copied()
            .filter(|&d| !below(d, self.cx))
            .collect()
    }

    /// Does class `d` declare `[Symbol.dispose]()`, or inherit it?
    fn has_hook(&self, d: DefId) -> bool {
        let mut cur = Some(d);
        for _ in 0..64 {
            let Some(a) = cur.and_then(|d| self.cx.adt(d)) else {
                return false;
            };
            if a.has_dispose {
                return true;
            }
            cur = a.base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
        }
        false
    }
}
