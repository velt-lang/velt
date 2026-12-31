//! `spawn`'s options (#211, #2187 step 9): `{ worker: i }` pins the task to a worker, and
//! `{ on: firstThread }` to the process's first thread, worker 0.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The worker index of `spawn(p, opts)`: `opts` is an object literal with an optional
    /// `worker: i64` (`{}` pins nothing). `p` must be a call or a task body: a promise that
    /// already started stays on its task.
    pub(super) fn spawn_worker(&mut self, p: &ast::Expr, opts: &ast::Expr) -> Option<hir::Expr> {
        if !not_started(p) {
            self.cx.error(
                Diagnostic::error(
                    "a started promise stays on its task; pass the call: `spawn(f(), { worker })`",
                    p.span,
                )
                .with_note("only a call or an async task body can be placed on a worker"),
            );
        }
        let mut o = opts;
        while let ast::ExprKind::Paren(x) = &o.kind {
            o = x;
        }
        let ast::ExprKind::Object(props) = &o.kind else {
            self.cx.error(
                Diagnostic::error("`spawn`'s options must be an object literal", opts.span)
                    .with_note("write `spawn(f(), { worker: i })`"),
            );
            return None;
        };
        let i64_ty = self.cx.ty.i64;
        let mut worker = None;
        // Whether a key given so far was `on`: two keys of which one is `on` give the place twice.
        let mut seen_on = false;
        for prop in props {
            let (name, value) = match prop {
                ast::ObjectProp::KeyValue(k, v) => (k, Some(v)),
                ast::ObjectProp::Shorthand(k) => (k, None),
                ast::ObjectProp::Spread(e) => {
                    self.cx.error(
                        Diagnostic::error("`spawn`'s options can't be spread", e.span)
                            .with_note("write `spawn(f(), { worker: i })`"),
                    );
                    continue;
                }
                ast::ObjectProp::Method(m) => {
                    self.cx.err(
                        "`spawn`'s options take no methods".to_string(),
                        m.sig.name.span,
                    );
                    continue;
                }
            };
            let on = name.name == "on";
            if name.name != "worker" && !on {
                self.cx.error(
                    Diagnostic::error(format!("unknown `spawn` option `{}`", name.name), name.span)
                        .with_note("the options are `worker` and `on`"),
                );
                continue;
            }
            let given = worker.is_some() || seen_on;
            seen_on |= on;
            if given {
                let msg = if on || seen_on {
                    "the task's place is given twice"
                } else {
                    "`worker` is given twice"
                };
                self.cx.error(
                    Diagnostic::error(msg, name.span)
                        .with_note("give one of `worker` and `on`, once"),
                );
                continue;
            }
            let ident;
            let v = match value {
                Some(v) => v,
                None => {
                    ident = ast::Expr {
                        id: ast::NodeId(u32::MAX),
                        kind: ast::ExprKind::Ident(name.clone()),
                        span: name.span,
                    };
                    &ident
                }
            };
            if on {
                // `on: firstThread` (#2187 step 9): the first thread is worker 0.
                let h = self.expr(v, None, Want::Move);
                if !self.first_thread(h.ty) {
                    if !matches!(self.cx.ty.kind(h.ty), TyKind::Error) {
                        let found = self.cx.display(h.ty);
                        self.cx.error(
                            Diagnostic::error(
                                format!("`on` takes `firstThread`, found `{found}`"),
                                h.span,
                            )
                            .with_note("import { firstThread } from \"velt/task\""),
                        );
                    }
                    continue;
                }
                // The value is dropped, so it names the constant: nothing in it runs.
                if !is_path(v) {
                    self.cx.error(
                        Diagnostic::error("`on` takes `firstThread` itself", v.span)
                            .with_note("write `{ on: firstThread }`"),
                    );
                    continue;
                }
                worker = Some(self.mk(
                    H::Lit(hir::Lit::Int(velt_common::U128::new(0))),
                    i64_ty,
                    name.span,
                ));
                continue;
            }
            let h = self.expr(v, Some(i64_ty), Want::Move);
            worker = Some(self.coerce(h, i64_ty));
        }
        worker
    }

    /// Is `ty` velt/task's `FirstThread`, the type of `firstThread`?
    fn first_thread(&self, ty: TyId) -> bool {
        match self.cx.ty.kind(ty) {
            TyKind::Adt(d, _) => self.cx.std_class(*d, &["FirstThread"]),
            _ => false,
        }
    }
}

/// `spawn(p, { worker })`'s `p`: a call (of a function, a method or a function value), an async
/// task body, or a conditional choosing between them; not a promise already started.
fn not_started(p: &ast::Expr) -> bool {
    match &p.kind {
        ast::ExprKind::Paren(x) => not_started(x),
        ast::ExprKind::Call { .. } | ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => {
            true
        }
        ast::ExprKind::Cond { then, els, .. } => not_started(then) && not_started(els),
        _ => false,
    }
}

/// A name or a member of one (`firstThread`, `task.firstThread`), in parentheses or not.
fn is_path(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => is_path(x),
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Member { object, .. } => is_path(object),
        _ => false,
    }
}
