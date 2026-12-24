//! Calling an `any` that holds no function (`f()` with `f` `undefined`, `o.missing()`): Node
//! throws a `TypeError` (`f is not a function`), which the program can catch (#1422). Typing
//! does not change: the call adds nothing to what its `try` throws. Lowering throws the error,
//! as `throw new TypeError(…)` does, when the innermost `catch` of the same function takes a
//! `TypeError` already (its type is `Error`, `TypeError`, a union with one, or `unknown` /
//! `any`, from what the rest of the `try` body throws). Anywhere else (no such `catch` around
//! the call in its function, a `finally` block, glue, the standard library) it stops the
//! process with the same message, but where the function's own error type takes that of a write a
//! proxy's trap refuses (`leaves_with_faults`).
//!
//! Any other error leaves a function only in the instance of it called where a `catch` takes one
//! (`Work::Raising`, #5594): a second one, whose error type holds a `TypeError` too, for the
//! functions that may raise one themselves or in a function they call (`Program::raisers`). Every
//! other call of the function calls the instance that stops the process, whose code and error type
//! know nothing of this.

use velt_common::Span;
use velt_sema::hir::{self, TyId, TyKind};

use super::any_member::ST_CLASS_CALL;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Terminator, Ty, STR_AGG};

impl super::Cx<'_> {
    /// What the instance of `d<targs>` throws that throws the `TypeError`s of Velt's own checks.
    pub(super) fn raising_throws(&mut self, d: hir::DefId, targs: &[TyId]) -> Option<TyId> {
        let t = self.hir.raisers().get(&d).copied();
        let t = t.map(|e| self.subst(e, targs));
        self.error_ty(t)
    }
}

impl FnLower<'_, '_> {
    /// `TypeError: <text> is not a function`, thrown or stopping (module docs). Ends the block.
    pub(super) fn not_fn_error(&mut self, text: &str) {
        let msg = format!("{text} is not a function");
        if !self.throw_type_error(&msg) {
            self.panic_msg(&format!("TypeError: {msg}"));
            self.terminate(Terminator::Unreachable);
        }
    }

    /// Does a `TypeError` here reach a `catch` of this function (module docs)?
    pub(super) fn routes_type_error(&mut self) -> bool {
        self.type_error_routed().is_some()
    }

    /// `throw new TypeError(msg)` to the `catch` that takes it (module docs), ending the block;
    /// `false`, with nothing emitted, where none does.
    pub(super) fn throw_type_error(&mut self, msg: &str) -> bool {
        let Some((d, te)) = self.type_error_routed() else {
            return false;
        };
        let str_ty = self.cx.intern(TyKind::Str);
        let span = Span::DUMMY;
        let lit = hir::Expr {
            kind: hir::ExprKind::Lit(hir::Lit::Str(msg.to_string())),
            ty: str_ty,
            span,
        };
        let new = hir::Expr {
            kind: hir::ExprKind::New {
                def: d,
                type_args: vec![],
                args: vec![lit],
            },
            ty: te,
            span,
        };
        self.throw(&new);
        true
    }

    /// `before` + the string at address `key` + `after`, in a fresh string local, its address,
    /// and the temporaries it was made from (theirs to drop). A symbol's key loses its U+FFFF, as a
    /// message known when compiling does (std/lang/hooks/panic.velt `panicKeyText`).
    pub(super) fn key_message(
        &mut self,
        before: &str,
        key: &Operand,
        after: &str,
    ) -> (vir::Local, Operand, [vir::Local; 2]) {
        use super::hook_calls::{self as hooks, ty, HookTy};
        let s = Ty::Agg(STR_AGG);
        let shown = self.temp(s);
        hooks::panic_key_text(self, ty::Str::arg(key.clone())).emit_to(self, Place::local(shown));
        let key = self.addr(Place::local(shown));
        let a = self.str_lit(before);
        let a = self.operand_addr(a, s);
        let ab = self.temp(s);
        let abp = self.addr(Place::local(ab));
        hooks::str_concat(self, ty::Str::arg(a), ty::Str::arg(key)).emit_to(self, Place::local(ab));
        let c = self.str_lit(after);
        let c = self.operand_addr(c, s);
        let all = self.temp(s);
        let allp = self.addr(Place::local(all));
        hooks::str_concat(self, ty::Str::arg(abp), ty::Str::arg(c))
            .emit_to(self, Place::local(all));
        (all, allp, [shown, ab])
    }

    /// `throw new TypeError(before + key + after)` (`key`: a string's address, shown as
    /// [`key_message`](Self::key_message) shows it) to the `catch` of this function that takes
    /// it (module docs), ending the block; `false`, with nothing emitted, where none does. A
    /// `TypeError` Node raises itself whose message names a key known only when the program
    /// runs (a proxy's `set` trap answering `false`, #3917). `made`: the string local `key` is in
    /// where it was made for the message, dropped here.
    pub(super) fn throw_type_error_key(
        &mut self,
        before: &str,
        (key, made): (&Operand, Option<vir::Local>),
        after: &str,
    ) -> bool {
        let hook = velt_common::std_hook!(key_type_error);
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
        let Some(h) = self.cx.std_hook_if_loaded(hook) else {
            return false;
        };
        let mut lit = |text: &str| {
            let s = self.str_lit(text);
            self.operand_addr(s, Ty::Agg(STR_AGG))
        };
        let (before, after) = (lit(before), lit(after));
        let fid = self.cx.func_for(h, vec![]);
        // (What its signature gives; it only throws.)
        let any = self.cx.any_ty();
        let args = vec![before, key.clone(), after];
        // The key is dropped on the error's way out.
        self.push_scope(ScopeKind::Block);
        if let Some(made) = made {
            let str_ty = self.cx.intern(TyKind::Str);
            self.own_place(Place::local(made), str_ty);
        }
        self.finish_call(Callee::Func(fid), args, any, Some(te));
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.pop_scope();
        true
    }

    /// Can [`throw_type_error_text`](Self::throw_type_error_text) throw here?
    pub(super) fn throws_type_error_text(&mut self) -> bool {
        let hook = velt_common::std_hook!(class_call_error);
        self.type_error_routed().is_some() && self.cx.std_hook_if_loaded(hook).is_some()
    }

    /// `throw new TypeError(msg)` of the string `msg` (taken) held as `any`, made at run time, to
    /// the `catch` that takes it, ending the block; `false`, with nothing emitted, where none does.
    pub(super) fn throw_type_error_text(&mut self, msg: Place) -> bool {
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
        // std's `classCallError(msg)`: `throw new TypeError(msg)` of a message held as `any`.
        let hook = velt_common::std_hook!(class_call_error);
        let Some(h) = self.cx.std_hook_if_loaded(hook) else {
            return false;
        };
        let any = self.cx.any_ty();
        // The message is dropped on the error's way out too.
        self.push_scope(ScopeKind::Block);
        self.own_place(msg.clone(), any);
        let fid = self.cx.func_for(h, vec![]);
        let unit = self.cx.intern(TyKind::Unit);
        let ba = self.addr(msg);
        self.finish_call(Callee::Func(fid), vec![ba], unit, Some(te));
        self.pop_scope();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        true
    }

    /// `throw new TypeError(msg)` as a runtime fault (frozen_mark.rs `frozen_fault`): to the
    /// `catch` of this function that takes it, else Node's `Uncaught TypeError: …` report. Ends
    /// the block. The report is written from the message: a program whose own code makes no
    /// `TypeError` has its class's constructor unchecked.
    pub(super) fn fault_type_error(&mut self, msg: &str) {
        if self.dead() || self.throw_type_error(msg) {
            return;
        }
        self.record_throw_loc();
        self.report_uncaught_text(&format!("TypeError: {msg}"));
        self.exit_uncaught();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
    }

    /// The prelude's `TypeError` class and type, when the innermost `catch` of this function
    /// can hold one as it is typed. A module state initializer's scope, or none, stops the
    /// search: the error would leave the function, which it never does (module docs). So does
    /// a `catch` that takes nothing: an outer one would skip its body.
    fn type_error_routed(&mut self) -> Option<(hir::DefId, TyId)> {
        if self.dead() || !(self.user_body || self.cast_routes) {
            return None;
        }
        let to = match self.catch_around() {
            Some(to) => to?,
            // Out of the function, to a caller that takes it.
            None if self.raising => self.throws?,
            None => self.leaves_with_faults().filter(|_| self.refusing)?,
        };
        let (d, te) = self.type_error_def()?;
        self.takes_error(to, te).then_some((d, te))
    }

    /// The type of the innermost `catch` around the code being lowered: `Some(None)` for one that
    /// takes nothing or where an error stops the program, `None` where there is none.
    pub(super) fn catch_around(&self) -> Option<Option<TyId>> {
        // A `finally` block is lowered on each edge out of its `try`, with the scopes the edge
        // leaves still in place: they don't enclose its code (`left_by_edge`).
        let scopes = self.scopes.iter().enumerate().rev();
        let mut inside = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        inside.find_map(|(_, s)| match &s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(*ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        })
    }

    /// Does a direct call of `def` here call its instance that throws the `TypeError`s of Velt's
    /// own checks (`Program::raisers`, #5594)? Where a `catch` takes one.
    pub(super) fn calls_raising(&mut self, def: hir::DefId) -> bool {
        self.user_body && self.cx.hir.raisers().contains_key(&def) && self.routes_type_error()
    }

    /// The error type of this function, where the `TypeError` of a write or a `delete` a proxy's
    /// trap refuses may leave it when no `catch` in it takes it: in a program that counts what the
    /// traps throw, where it is part of what a function throws (velt_sema `proxy_refusals.rs`,
    /// #5474). No other fault is.
    pub(super) fn leaves_with_faults(&self) -> Option<TyId> {
        self.throws.filter(|_| self.cx.hir.proxy_field_errors())
    }

    /// The prelude's `TypeError` class and its type (looked up once per program).
    pub(super) fn type_error_def(&mut self) -> Option<(hir::DefId, TyId)> {
        crate::lower::record::answer("type_error_def", (), || self.find_type_error_def())
    }

    fn find_type_error_def(&mut self) -> Option<(hir::DefId, TyId)> {
        let hir = self.cx.hir;
        let found = *self.cx.prelude_type_error.get_or_insert_with(|| {
            let name = velt_common::std_item!(prelude_error, "TypeError");
            (hir.all_defs().iter())
                .position(|d| matches!(d, hir::Def::Adt(a) if !a.absent && a.name == name))
                .map(|i| hir::DefId(i as u32))
        });
        let d = found?;
        Some((d, self.cx.intern(TyKind::Adt(d, vec![]))))
    }

    /// Can an error of type `to` hold one of type `from` ([`widen_error`](Self::widen_error)'s
    /// conversions)? One of a union, each error of it: a `set` trap that throws a `RangeError`
    /// throws `RangeError | TypeError`, a part of a body's three classes (#5493).
    pub(super) fn takes_error(&mut self, to: TyId, from: TyId) -> bool {
        if to == from || self.cx.is_dynamic(to) {
            return true;
        }
        if self.cx.is_union(from) {
            let members = self.union_members(from);
            return members.into_iter().all(|m| self.takes_error(to, m));
        }
        if let TyKind::Option(payload, _) = self.cx.kind(to) {
            return self.takes_error(payload, from);
        }
        if self.cx.is_union(to) {
            return self.member_variant(to, from).is_some() || self.dynamic_member(to).is_some();
        }
        self.cx.is_class(to) && self.cx.bases_of(from).contains(&to)
    }

    /// After a call through `any` whose status is `st`: `ST_CLASS_CALL` (a class object called
    /// without `new`, `pc(1)`; any_glue.rs) leaves Node's message in the `any` at `out` (of type
    /// `any_ty`). Its `TypeError` (std's `classCallError`) is thrown where a `catch` of this
    /// function takes one, as `not_fn_error`'s; anywhere else the process stops with the message.
    pub(super) fn class_call_check(&mut self, st: &Operand, out: Place, any_ty: TyId) {
        if self.dead() {
            return;
        }
        let is = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_CLASS_CALL, Ty::U8)),
        );
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let hook = self
            .cx
            .std_hook_if_loaded(velt_common::std_hook!(class_call_error));
        match (self.type_error_routed(), hook) {
            (Some((_, te)), Some(h)) => {
                let fid = self.cx.func_for(h, vec![]);
                let unit = self.cx.intern(TyKind::Unit);
                let oa = self.addr(out.clone());
                self.finish_call(Callee::Func(fid), vec![oa], unit, Some(te));
                self.drop_glue(out, any_ty);
                self.terminate(Terminator::Unreachable);
            }
            _ => {
                let str_ty = self.cx.intern(TyKind::Str);
                let msg = self.any_unbox(&out, any_ty, str_ty);
                let m = Place::local(self.copy_to_temp(msg, Ty::Agg(STR_AGG)));
                let ma = self.addr(m);
                self.panic_with_key("", &ma, "");
                self.terminate(Terminator::Unreachable);
            }
        }
        self.switch_to(no);
    }
}
