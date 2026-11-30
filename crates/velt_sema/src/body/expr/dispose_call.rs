//! Explicit `x[Symbol.dispose]()` on a value whose type has the drop hook: the value is
//! dropped right there (the hook runs, then its fields drop), so a resource can be released
//! before the end of its scope. The receiver is moved into a temporary of a block expression,
//! which drop elaboration then drops like any other local; the hook can never run twice.
//! Through an interface or a type parameter the call is rejected: the value's own drop would
//! run the hook a second time.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind};
use crate::collect::{lookup_method, Found, DISPOSE};
use crate::hir::{self, ExprKind as H, StmtKind as S, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `recv[Symbol.dispose](args)`.
    pub(super) fn explicit_dispose(
        &mut self,
        mut recv: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        if !self.has_drop_hook(recv.ty) {
            let found = self.cx.display(recv.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`{found}` has no `[Symbol.dispose]()` drop hook to call"),
                    span,
                )
                .with_note("only a class or struct that declares `[Symbol.dispose]()` (or inherits it) can be disposed of explicitly"),
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        if !args.is_empty() {
            self.cx.err("`[Symbol.dispose]()` takes no arguments", span);
            self.check_args_loose(args);
        }
        let cleanup = self.f.using_disposes.iter().find(|(s, _)| *s == span);
        if let Some(&(_, l)) = cleanup {
            return self.using_cleanup(recv, l, span);
        }
        if let Some(&(_, l)) = self.f.using_drops.iter().find(|(s, _)| *s == span) {
            // After an `await using`'s `[Symbol.asyncDispose]()`: dropped without the sync hook.
            let local = &self.f.locals[l.0 as usize];
            let (lty, lspan) = (local.ty, local.span);
            let whole = self.mk(H::Local(l, UseMode::Borrow), lty, lspan);
            let drop = H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::DropDisposed),
                args: vec![whole],
            };
            return self.mk(drop, self.cx.ty.unit, span);
        }
        if let H::Local(l, _) = recv.kind {
            if self.local_kind(l) == LocalKind::Using {
                let name = self.f.locals[l.0 as usize].name.clone();
                self.cx.error(
                    Diagnostic::error(
                        format!("`{name}` is disposed at the end of its block: it is declared with `using`"),
                        span,
                    )
                    .with_note("declare it with `const` to dispose of it earlier"),
                );
                return self.error_expr(span);
            }
        }
        set_place_mode(&mut recv, UseMode::Move);
        let tmp = self.new_local("<disposed>", recv.ty, false, span, LocalKind::Temp);
        let stmt = hir::Stmt {
            kind: S::Let {
                local: tmp,
                init: Some(recv),
            },
            span,
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: None,
            span,
        };
        let unit = self.cx.ty.unit;
        self.mk(H::Block(block), unit, span)
    }

    /// The cleanup of `using` local `l` (`body/using.rs`), `recv` its class object (narrowed to
    /// not `null`): the hook called as a method, so that what it throws goes to the enclosing
    /// code, then the object dropped without it (`Intrinsic::DropDisposed`, also when the hook
    /// threw), which leaves `l` null:
    ///
    /// ```text
    /// if (isUnique(x)) { try { x[Symbol.dispose]() } finally { dropDisposed(x) } }
    /// ```
    ///
    /// An object something else still holds is left to its last drop, whose glue runs the hook.
    fn using_cleanup(&mut self, mut recv: hir::Expr, l: hir::LocalId, span: Span) -> hir::Expr {
        set_place_mode(&mut recv, UseMode::Borrow);
        let prop = ast::Ident {
            name: DISPOSE.to_string(),
            span,
        };
        let outer = std::mem::replace(&mut self.f.using_hook, true);
        let hook = self.method_call_at(recv.clone(), &prop, &[], &[], None, span, false);
        self.f.using_hook = outer;
        let local = &self.f.locals[l.0 as usize];
        let (lty, lspan) = (local.ty, local.span);
        // A hook that takes `this` by value (it stores it, as a pool's `release(this)` does)
        // gets a share, which the drop below still releases (`crate::ownership::soft`).
        if !self.f.soft_moves.contains(&recv.span) {
            self.f.soft_moves.push(recv.span);
        }
        let whole = self.mk(H::Local(l, UseMode::Borrow), lty, lspan);
        let unit = self.cx.ty.unit;
        let drop = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::DropDisposed),
            args: vec![whole],
        };
        let drop = self.mk(drop, unit, span);
        let stmt = |kind| hir::Stmt { kind, span };
        let block = |stmts| hir::Block {
            stmts,
            value: None,
            span,
        };
        let guarded = stmt(S::Try {
            body: block(vec![stmt(S::Expr(hook))]),
            catch: None,
            finally: Some(block(vec![stmt(S::Expr(drop))])),
        });
        let bool_ty = self.cx.ty.bool_;
        let unique = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::IsUnique),
            args: vec![recv],
        };
        let out = stmt(S::If {
            cond: self.mk(unique, bool_ty, span),
            then: block(vec![guarded]),
            els: None,
        });
        self.mk(H::Block(block(vec![out])), unit, span)
    }

    /// Does a value of type `ty` have a `[Symbol.dispose]()` drop hook (declared by its class
    /// or an ancestor)?
    fn has_drop_hook(&mut self, ty: hir::TyId) -> bool {
        let TyKind::Adt(d, args) = self.cx.ty.kind(ty).clone() else {
            return false;
        };
        match lookup_method(self.cx, d, &args, DISPOSE) {
            Some(Found::Class { m, owner, .. }) if !m.is_static => {
                self.cx.adt(owner).is_some_and(|a| a.has_dispose)
            }
            _ => false,
        }
    }
}
