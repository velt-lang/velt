//! Explicit `x[Symbol.dispose]()` on a class object whose class has the drop hook: the hook is
//! called as a method right there, as in JavaScript, also when `x` is `this`, a field or a value
//! something else holds (#4920); then this reference is dropped without the hook: freed when it
//! was the last, else the object lives on with the table whose drop runs no hook
//! (`dispose_at_call`, `hir::Program::disposed_explicitly`).
//!
//! Through an interface: `dispose_iface.rs`. Through a type parameter the call is rejected: the
//! value's own drop would run the hook a second time.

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
        recv: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        if let TyKind::Dyn(iface, _) = *self.cx.ty.kind(recv.ty) {
            return self.iface_dispose(recv, iface, args, span);
        }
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
        if self.f.iface_drops.contains(&span) {
            return self.drop_disposed(recv, span);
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
        if self.disposed_by_using(&recv, span) {
            return self.error_expr(span);
        }
        self.dispose_at_call(recv, span)
    }

    /// The reference in local `recv` to a class object let go of without the hook, whoever else
    /// holds the object (`Intrinsic::DropDisposed`).
    fn drop_disposed(&mut self, mut recv: hir::Expr, span: Span) -> hir::Expr {
        if let TyKind::Adt(d, _) = self.cx.ty.kind(recv.ty) {
            self.cx.disposed_explicitly.insert(*d);
        }
        set_place_mode(&mut recv, UseMode::Move);
        if !self.f.soft_moves.contains(&recv.span) {
            self.f.soft_moves.push(recv.span);
        }
        let tmp = self.new_local("<disposed>", recv.ty, false, span, LocalKind::Temp);
        let t = self.mk(H::Local(tmp, UseMode::Borrow), recv.ty, span);
        let drop = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::DropDisposed),
            args: vec![t],
        };
        let unit = self.cx.ty.unit;
        let drop = self.mk(drop, unit, span);
        let stmt = |kind| hir::Stmt { kind, span };
        let held = S::Let {
            local: tmp,
            init: Some(recv),
        };
        let block = hir::Block {
            stmts: vec![stmt(held), stmt(S::Expr(drop))],
            value: None,
            span,
        };
        self.mk(H::Block(block), unit, span)
    }

    /// Reports an explicit dispose at `span` of `recv`, a `using` local.
    pub(super) fn disposed_by_using(&mut self, recv: &hir::Expr, span: Span) -> bool {
        let H::Local(l, _) = recv.kind else {
            return false;
        };
        if self.local_kind(l) != LocalKind::Using {
            return false;
        }
        let name = self.f.locals[l.0 as usize].name.clone();
        self.cx.error(
            Diagnostic::error(
                format!(
                    "`{name}` is disposed at the end of its block: it is declared with `using`"
                ),
                span,
            )
            .with_note("declare it with `const` to dispose of it earlier"),
        );
        true
    }

    /// `x[Symbol.dispose]()` of class object `recv` outside a `using` cleanup: the hook called as
    /// a method right there, as in JavaScript, also when `x` is `this`, a field, or a value
    /// something else holds, then this reference dropped without it (`Intrinsic::DropDisposed`,
    /// also when the hook threw):
    ///
    /// ```text
    /// { const t = x; try { t[Symbol.dispose]() } finally { dropDisposed(t) } }
    /// ```
    ///
    /// `t` takes `x` over where `x` is dead and shares it otherwise (`crate::ownership::soft`).
    /// An object that lives on gets its class's table whose drop runs no hook (velt_vir
    /// glue/dispose_keeps.rs, for the classes of `Program::disposed_explicitly`), so its last
    /// drop doesn't run the hook a second time; a later explicit call or a `using` cleanup runs
    /// it again, as JavaScript calls the method each time. In a generator, whose `finally`
    /// cannot throw (`generators.rs`), the drop follows the call without the `try`: a hook that
    /// throws there leaves the hook to the object's last drop.
    fn dispose_at_call(&mut self, mut recv: hir::Expr, span: Span) -> hir::Expr {
        if let TyKind::Adt(d, _) = self.cx.ty.kind(recv.ty) {
            self.cx.disposed_explicitly.insert(*d);
        }
        let ty = recv.ty;
        set_place_mode(&mut recv, UseMode::Move);
        if !self.f.soft_moves.contains(&recv.span) {
            self.f.soft_moves.push(recv.span);
        }
        let tmp = self.new_local("<disposed>", ty, false, span, LocalKind::Temp);
        let stmt = |kind| hir::Stmt { kind, span };
        let block = |stmts| hir::Block {
            stmts,
            value: None,
            span,
        };
        let held = stmt(S::Let {
            local: tmp,
            init: Some(recv),
        });
        let t = self.mk(H::Local(tmp, UseMode::Borrow), ty, span);
        let prop = ast::Ident {
            name: DISPOSE.to_string(),
            span,
        };
        let outer = std::mem::replace(&mut self.f.using_hook, true);
        let hook = self.method_call_at(t.clone(), &prop, &[], &[], None, span, false);
        self.f.using_hook = outer;
        let unit = self.cx.ty.unit;
        let drop = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::DropDisposed),
            args: vec![t],
        };
        let drop = self.mk(drop, unit, span);
        if self.f.yield_ty.is_some() {
            let stmts = vec![held, stmt(S::Expr(hook)), stmt(S::Expr(drop))];
            return self.mk(H::Block(block(stmts)), unit, span);
        }
        let guarded = stmt(S::Try {
            body: Box::new(block(vec![stmt(S::Expr(hook))])),
            catch: None,
            finally: Some(Box::new(block(vec![stmt(S::Expr(drop))]))),
        });
        self.mk(H::Block(block(vec![held, guarded])), unit, span)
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
    /// `isUnique` is true for an object something else holds too, as its class is disposed of
    /// explicitly here (`hir::Program::disposed_explicitly`): the hook runs now, and the object's
    /// last drop doesn't run it again (#7738).
    fn using_cleanup(&mut self, mut recv: hir::Expr, l: hir::LocalId, span: Span) -> hir::Expr {
        // The hook runs here whoever else holds the object (velt_vir `disposes_kept`).
        if let TyKind::Adt(d, _) = self.cx.ty.kind(recv.ty) {
            self.cx.disposed_explicitly.insert(*d);
        }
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
            body: Box::new(block(vec![stmt(S::Expr(hook))])),
            catch: None,
            finally: Some(Box::new(block(vec![stmt(S::Expr(drop))]))),
        });
        let bool_ty = self.cx.ty.bool_;
        let unique = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::IsUnique),
            args: vec![recv],
        };
        let out = stmt(S::If {
            cond: Box::new(self.mk(unique, bool_ty, span)),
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
