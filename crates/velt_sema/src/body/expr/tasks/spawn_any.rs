//! The warning at `spawn(f(x) as Promise<T>)` where `f` is an `any`. Such a call gives its promise in an
//! `any`, so it has run up to its first `await` when `spawn` gets it, on the task that called it, and it goes
//! on there: the spawned task only waits for it. Without a word the work of four such tasks runs on one
//! thread. What `f` is no one knows before the program runs (a plain function, or one that changes what it
//! captured), so it isn't moved to another thread unasked.
//!
//! So is the call in `spawn(g(x) as Promise<T>)` of an async function `g` that returns a `Promise<any>`: the
//! cast makes another promise, which waits for `g`'s on this task. Around `spawn` it costs nothing.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::switch::cases::source_text;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, TyKind};
use crate::visit_ref;

impl FnCx<'_, '_> {
    /// Warns where the promise `p` that `spawn(arg)` is given comes out of an `any`, or is made of a `Promise<any>`.
    /// Not of a promise made before (`const p = f(x); spawn(p as Promise<T>)`), which says that it runs here.
    pub(super) fn warn_spawned_any(&mut self, arg: &ast::Expr, p: &hir::Expr) {
        if self.cx.scopes[self.module].is_library {
            return;
        }
        for call in called(arg) {
            let mut at = At {
                span: call.span,
                dynamic: false,
                typed: false,
                cx: self.cx,
            };
            visit_ref::expr(p, &mut at);
            if !at.dynamic {
                continue;
            }
            let typed = at.typed;
            let msg = match typed {
                true => "this call runs on the thread of the task that spawns it: its `Promise<any>` is given as another promise, which waits for it there",
                false => "this call runs on the thread of the task that spawns it: its promise comes out of an `any`, so it has started before `spawn` gets it",
            };
            let known = |d: &Diagnostic| {
                d.message == msg && d.labels.first().map(|l| l.span) == Some(call.span)
            };
            if self.cx.diags.iter().any(known) {
                continue;
            }
            let name = match &call.kind {
                ast::ExprKind::Call { callee, .. } => source_text(callee),
                _ => continue,
            };
            let here = match name.contains("the value") {
                true => "...".to_string(),
                false => format!("{name}(...)"),
            };
            let note = match typed {
                true => format!("write the cast around `spawn` to run it on any worker: `spawn({here}) as Promise<...>`"),
                false => format!("write `spawn(async () => await {here})` to run it on any worker, or give the function its type; to keep it on this thread, start it first: `const p = {here}; spawn(p as Promise<...>)`"),
            };
            self.cx
                .error(Diagnostic::warning(msg, call.span).with_note(note));
        }
    }
}

/// The calls whose promise `spawn(e)` is given: `e`, either branch of a conditional, or what `??`, `||` and `&&`
/// give (the left side of `&&` is given only where it is falsy, which no promise is).
fn called(e: &ast::Expr) -> Vec<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Call { .. } => vec![e],
        ast::ExprKind::Paren(e) | ast::ExprKind::NonNull(e) | ast::ExprKind::Unsafe(e) => called(e),
        ast::ExprKind::Comma(es) => es.last().map(called).unwrap_or_default(),
        ast::ExprKind::Cast { expr, .. } => called(expr),
        ast::ExprKind::Cond { then, els, .. } => both(then, els),
        ast::ExprKind::Binary { op, lhs, rhs } => match op {
            ast::BinaryOp::Nullish | ast::BinaryOp::Or => both(lhs, rhs),
            ast::BinaryOp::And => called(rhs),
            _ => vec![],
        },
        _ => vec![],
    }
}

fn both<'e>(a: &'e ast::Expr, b: &'e ast::Expr) -> Vec<&'e ast::Expr> {
    let mut out = called(a);
    out.extend(called(b));
    out
}

/// What was made of the call at `span`: itself, and what makes the promise `spawn` takes of its value.
struct At<'a, 'c> {
    span: Span,
    /// A value of type `any` (or like it).
    dynamic: bool,
    /// The call, where it returns a promise of its own: an async function's `Promise<any>`.
    typed: bool,
    cx: &'a Ctx<'c>,
}

impl visit_ref::Visit for At<'_, '_> {
    fn expr(&mut self, e: &hir::Expr) {
        if e.span != self.span {
            return;
        }
        self.dynamic |= self.cx.dynamic(e.ty).is_some();
        if let (H::Call { args, .. }, TyKind::Promise(..)) = (&e.kind, self.cx.ty.kind(e.ty)) {
            // A conversion is given the call's value; the call itself what stands inside it.
            self.typed |= args.iter().all(|a| a.span != self.span);
        }
    }
}
