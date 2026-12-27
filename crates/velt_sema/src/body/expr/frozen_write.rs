//! The test of a frozen mark before a field write (`crate::freezable`, #2623): in the round
//! that knows the freezable types, `o.f = v` (and `o.f += v`, `o.f ??= v`, `o.f++`) of one
//! runs `if (IsFrozen(o)) frozenWriteError("f")`, Node's `TypeError` as a runtime fault (a
//! `catch` of the same function takes it: `catch_any.rs`, `hook_calls::Call::emit_fault`): after
//! the value is evaluated, as in Node (`Self::frozen_after_value`). A write of an absent optional
//! field throws Node's other message, `frozenAddError`; `Object.defineProperty`'s writes throw
//! its own (`frozenDefineError`, `frozenDefineAddError`), and so does a `delete` of an optional
//! field the object has (`frozenDeleteError`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::assign_paths::{is_plain_path, is_pure_place};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::symbols::Presence;

impl FnCx<'_, '_> {
    /// Before writing field `prop` of `object` (a value of type `t`): the test of its frozen
    /// mark when `t` is freezable (module docs), put before the assignment (`call_temps`), where
    /// [`Self::frozen_after_value`] takes it to put it after the value.
    pub(super) fn frozen_write_check(
        &mut self,
        object: &ast::Expr,
        t: TyId,
        prop: &ast::Ident,
        span: Span,
    ) {
        if self.cx.object_impls.views.lost.contains(&span) {
            let stop = self.lost_record_write(&prop.name, false, span);
            self.call_temps.push(stop);
            return;
        }
        // Generic code's `x: T` is tested at each instance, as `Object.isFrozen(x)` is (velt_vir
        // `frozen_mark.rs`): `false` for one whose objects keep no mark.
        let of = self.cx.ty.opt_payload(t).unwrap_or(t);
        let param = matches!(self.cx.ty.kind(of), TyKind::Param(_));
        if param {
            if !is_plain_path(object) && !is_pure_place(object) {
                return;
            }
            if let Some(w) = self.cx.object_copies.writes.last_mut() {
                w.checkable |= w.span == prop.span && w.ty.is_none() && !w.dynamic;
            }
            if self.cx.objects.frozen_keys.is_empty() {
                return;
            }
        } else if !self.cx.frozen_checked(t) {
            return;
        }
        if !param && !is_plain_path(object) {
            // Not a type the program freezes itself: as without a mark (`Ctx::frozen_peer`).
            if self.cx.frozen_peer(t) {
                return;
            }
            let shown = self.cx.display(t);
            self.cx.error(
                Diagnostic::error(
                    format!("a write to a field of a `{shown}` reached through a call, in a program that freezes `{shown}` values, is not supported yet"),
                    object.span,
                )
                .with_note("the write is checked against the object's frozen mark (`Object.freeze`): hold the object in a variable first"),
            );
            return;
        }
        // The module of the errors, which no program loads by default (`ON_DEMAND_MODULES`).
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        self.cx.frozen_through_proxy(span);
        let bool_ = self.cx.ty.bool_;
        let x = self.expr(object, None, Want::Borrow);
        // `true`: not of a proxy with a `set` trap, which the write runs: it answers for the object.
        let write = self.mk(H::Lit(hir::Lit::Bool(true)), bool_, span);
        let cond = self.intrinsic(Intrinsic::IsFrozen, vec![x, write], bool_, span);
        let unit = self.cx.ty.unit;
        let proxies = self.may_be_typed_proxy(t) && self.cx.program_constructs_proxies();
        let error = |cx: &mut Self, add: bool| {
            let name = cx.str_lit(&prop.name, prop.span);
            let name = ty::Str::of(name);
            match (cx.defining, add) {
                (true, false) => hooks::frozen_define_error(name).emit_fault(cx, unit, span),
                (true, true) => hooks::frozen_define_add_error(name).emit_fault(cx, unit, span),
                (false, false) => hooks::frozen_write_error(name).emit_fault(cx, unit, span),
                (false, true) => hooks::frozen_add_error(name).emit_fault(cx, unit, span),
            }
        };
        // An optional field left out is added by the write: Node's "Cannot add property".
        let then = match self.cx.declared_presence(t, &prop.name) {
            Some(Presence::Optional(flag)) => {
                let o = self.expr(object, None, Want::Borrow);
                let present = self.present_test(o, &prop.name, flag, span);
                let (write, mut add) = (error(self, false), error(self, true));
                // On a proxy the property is defined, not added.
                if proxies && !self.defining {
                    self.defining = true;
                    let define = error(self, true);
                    self.defining = false;
                    let o = self.expr(object, None, Want::Borrow);
                    let proxy = self.intrinsic(Intrinsic::IsTypedProxy, vec![o], bool_, span);
                    let kind = H::If {
                        cond: Box::new(proxy),
                        then: Box::new(define),
                        els: Box::new(add),
                    };
                    add = self.mk(kind, unit, span);
                }
                let kind = H::If {
                    cond: Box::new(present),
                    then: Box::new(write),
                    els: Box::new(add),
                };
                self.mk(kind, unit, span)
            }
            _ => error(self, false),
        };
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(self.unit_expr(span)),
        };
        let guard = self.mk(kind, unit, span);
        self.call_temps.push(hir::Stmt {
            kind: hir::StmtKind::Expr(guard),
            span,
        });
    }

    /// The `TypeError` that stops a write (or, `delete`, a delete) of field `name` of a copy of a
    /// record (`crate::record_cast_views`), at `span`, as a frozen object's does.
    pub(super) fn lost_record_write(&mut self, name: &str, delete: bool, span: Span) -> hir::Stmt {
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let unit = self.cx.ty.unit;
        let does = match delete {
            true => "delete",
            false => "assign to",
        };
        let name = self.cx.shown_name(name);
        let said = format!("Cannot {does} '{name}': the record cast to this type would not see it (not supported yet)");
        let said = ty::Str::of(self.str_lit(&said, span));
        let stop = hooks::write_refused(said).emit_fault(self, unit, span);
        hir::Stmt {
            kind: hir::StmtKind::Expr(stop),
            span,
        }
    }

    /// `h`, a cast of a record: where it would make a copy the program could tell from the record
    /// (`Views::stopped`), the `TypeError` a value of another type gets.
    pub(super) fn stopped_record_cast(&mut self, h: hir::Expr) -> hir::Expr {
        let hir::ExprKind::Call { args, .. } = &h.kind else {
            return h;
        };
        let at = args.first().map(|a| a.span);
        if !at.is_some_and(|at| self.cx.object_impls.views.record_stopped.contains(&at)) {
            return h;
        }
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let (unit, span) = (self.cx.ty.unit, h.span);
        let t = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        let shown = self.cx.display(t);
        let article = super::iface_notes::article(&shown);
        let said = format!("the value is not {article} {shown} (it is an object)");
        let said = ty::Str::of(self.str_lit(&said, span));
        let kind = hir::StmtKind::Expr(hooks::write_refused(said).emit_fault(self, unit, span));
        self.with_lets(vec![hir::Stmt { kind, span }], h)
    }

    /// Before `delete object.name` of an optional field: the test of the mark of `object` (a value
    /// of type `t`), as [`Self::frozen_write_check`] has it for a write, which reports what can't
    /// be tested. Deleting a field the object lacks does nothing, also in Node.
    pub(super) fn frozen_delete_check(
        &mut self,
        object: &ast::Expr,
        t: TyId,
        name: &str,
        span: Span,
    ) -> Option<hir::Stmt> {
        if !self.cx.frozen_checked(t) || !is_plain_path(object) {
            return None;
        }
        let Some(Presence::Optional(flag)) = self.cx.declared_presence(t, name) else {
            return None;
        };
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let (unit, bool_) = (self.cx.ty.unit, self.cx.ty.bool_);
        let x = self.expr(object, None, Want::Borrow);
        let frozen = self.intrinsic(Intrinsic::IsFrozen, vec![x], bool_, span);
        let o = self.expr(object, None, Want::Borrow);
        let present = self.present_test(o, name, flag, span);
        let shown = self.str_lit(name, span);
        let error = hooks::frozen_delete_error(ty::Str::of(shown)).emit_fault(self, unit, span);
        let cond = H::Logical {
            op: hir::LogicOp::And,
            lhs: Box::new(frozen),
            rhs: Box::new(present),
        };
        let kind = H::If {
            cond: Box::new(self.mk(cond, bool_, span)),
            then: Box::new(error),
            els: Box::new(self.unit_expr(span)),
        };
        Some(hir::Stmt {
            kind: hir::StmtKind::Expr(self.mk(kind, unit, span)),
            span,
        })
    }

    /// The test [`Self::frozen_write_check`] put before a write of `at`, taken back.
    pub(super) fn take_frozen_guard(&mut self, at: Span) -> Option<hir::Stmt> {
        take_guard(&mut self.call_temps, at)
    }

    /// Assignment `h` of target `at`, the frozen test (if any) among its target's hidden
    /// statements `temps` moved after its value: the value goes into a temporary, then the test
    /// runs, then the store, so `a.x = f()` on a frozen `a` calls `f` before it throws, as in
    /// Node.
    pub(super) fn frozen_after_value(
        &mut self,
        at: Span,
        mut h: hir::Expr,
        temps: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let Some(guard) = take_guard(temps, at) else {
            return h;
        };
        let span = guard.span;
        let unit = self.unit_expr(span);
        let Some(value) = assign_value(&mut h).map(|v| std::mem::replace(v, unit)) else {
            // No store of a value (a setter): the test runs first.
            temps.push(guard);
            return h;
        };
        let (vty, vspan) = (value.ty, value.span);
        // A variable moved into the temporary would keep the `try` around the write from being
        // plain (`plain_try`), and its `catch` from taking the write's `TypeError`:
        // in a `try` with a `catch`, the value is shared instead, as a dynamic one is
        // (`shares_in_catch`).
        let value = match value.kind {
            H::Local(x, UseMode::Move) if self.f.catch_depth > 0 => {
                let read = self.mk(H::Local(x, UseMode::Borrow), vty, vspan);
                self.intrinsic(Intrinsic::Share, vec![read], vty, vspan)
            }
            _ => value,
        };
        let l = self.new_local("frozen_value", vty, false, vspan, LocalKind::Temp);
        let set = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: l,
                init: Some(value),
            },
            span: vspan,
        };
        let read = self.mk(H::Local(l, UseMode::Move), vty, vspan);
        let value = self.with_lets(vec![set, guard], read);
        *assign_value(&mut h).expect("ICE: the assignment found above") = value;
        h
    }
}

/// The frozen test of a write of `at` among `stmts` (`frozen_write_check`), taken out.
fn take_guard(stmts: &mut Vec<hir::Stmt>, at: Span) -> Option<hir::Stmt> {
    let guard = |s: &hir::Stmt| match &s.kind {
        hir::StmtKind::Expr(e) => match &e.kind {
            H::If { cond, .. } => matches!(
                cond.kind,
                H::Call {
                    callee: Callee::Intrinsic(Intrinsic::IsFrozen),
                    ..
                }
            ),
            // `lost_record_write`.
            H::Call {
                callee: Callee::Def(..),
                ..
            } => true,
            _ => false,
        },
        _ => false,
    };
    let found = stmts.iter().rposition(|s| s.span == at && guard(s));
    found.map(|i| stmts.remove(i))
}

/// Does `e` store a value: an `Assign` or `CompoundAssign`, or a block holding one?
fn stores(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Assign { .. } | H::CompoundAssign { .. } => true,
        H::Block(b) => {
            b.stmts.iter().any(|s| match &s.kind {
                hir::StmtKind::Expr(x) => stores(x),
                _ => false,
            }) || b.value.as_deref().is_some_and(stores)
        }
        _ => false,
    }
}

/// The value of the first store [`stores`] finds in `e`.
fn assign_value(e: &mut hir::Expr) -> Option<&mut hir::Expr> {
    match &mut e.kind {
        H::Assign { value, .. } | H::CompoundAssign { value, .. } => Some(value),
        H::Block(b) => {
            let i = b.stmts.iter().position(|s| match &s.kind {
                hir::StmtKind::Expr(x) => stores(x),
                _ => false,
            });
            match i {
                Some(i) => match &mut b.stmts[i].kind {
                    hir::StmtKind::Expr(x) => assign_value(x),
                    _ => None,
                },
                None => b.value.as_deref_mut().and_then(assign_value),
            }
        }
        _ => None,
    }
}
