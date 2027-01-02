//! Calling an `any` that holds no function (`f()` with `f` `undefined`, `o.missing()`): Node
//! throws a `TypeError` (`f is not a function`), which the program can catch (#1422). Typing
//! does not change: the call adds nothing to what its `try` throws. Lowering throws the error,
//! as `throw new TypeError(…)` does, when the innermost `catch` of the same function takes a
//! `TypeError` already (its type is `Error`, `TypeError`, a union with one, or `unknown` /
//! `any`, from what the rest of the `try` body throws). Anywhere else (no such `catch` around
//! the call in its function, a `finally` block, glue, the standard library) it stops the
//! process with the same message: the error never leaves the function, but where the function's own
//! error type takes that of a write a proxy's trap refuses (`leaves_with_faults`).

use velt_common::Span;
use velt_sema::hir::{self, TyId, TyKind};

use super::any_member::ST_CLASS_CALL;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// `TypeError: <text> is not a function`, thrown or stopping (module docs). Ends the block.
    pub(super) fn not_fn_error(&mut self, text: &str) {
        let msg = format!("{text} is not a function");
        if !self.throw_type_error(&msg) {
            self.uncaught_type_error(&msg);
        }
    }

    /// Does a `TypeError` here reach a `catch` of this function (module docs)?
    pub(super) fn routes_type_error(&mut self) -> bool {
        self.type_error_routed().is_some()
    }

    /// `throw new TypeError(msg)` to the `catch` that takes it (module docs), ending the block;
    /// `false`, with nothing emitted, where none does.
    pub(super) fn throw_type_error(&mut self, msg: &str) -> bool {
        // A symbol key shows as Node writes it (as in a stop's text, `panic_lit`).
        let msg = &msg.replace("\u{ffff}Symbol(", "Symbol(");
        let Some(te) = self.type_error_to() else {
            return false;
        };
        // With one error type for all most such errors leave the function: a call each, where the
        // error made here, eight times for one read of a member, kept it from being inlined.
        let hook = velt_common::std_hook!(text_type_error);
        let one = self.cx.hir.types().one_error.is_some();
        // The hook for `any` is absent where the program never holds one.
        // Both hooks throw, so there is no second path for a normal return.
        let helper = || {
            self.cx.std_hook_live(hook).or_else(|| {
                self.cx
                    .std_hook_live(velt_common::std_hook!(assertion_failed))
            })
        };
        if let Some(h) = one.then(helper).flatten() {
            let text = self.str_lit(msg);
            let text = self.operand_addr(text, Ty::Agg(STR_AGG));
            self.call_type_error(h, vec![text], te);
            return true;
        }
        let new = self.type_error_new(msg, te);
        self.throw(&new);
        true
    }

    /// `throw new TypeError(msg)` of a text put together at run time, which begins with the name of the
    /// class ([`hir::leading_text`]); `false`, with nothing emitted, where no `catch` takes it.
    pub(super) fn throw_made_type_error(&mut self, msg: &hir::Expr) -> bool {
        let Some(te) = self.type_error_to() else {
            return false;
        };
        let live = |h| self.cx.std_hook_live(h);
        let hook = live(velt_common::std_hook!(text_type_error))
            .or_else(|| live(velt_common::std_hook!(assertion_failed)));
        let Some(h) = hook else {
            return false;
        };
        let mut msg = msg.clone();
        without_class(&mut msg);
        // The error takes the text over.
        let text = match self.expr(&msg) {
            Operand::Copy(p) if !self.take_temp(&p) => {
                let str_ty = self.cx.str_ty();
                self.share_value(Operand::Copy(p), str_ty)
            }
            text => text,
        };
        let text = self.operand_addr(text, Ty::Agg(STR_AGG));
        self.call_type_error(h, vec![text], te);
        true
    }

    /// The type of a `TypeError` thrown here, if it goes anywhere. One of a function found to throw
    /// nothing is an error can_throw/ didn't count: the function is lowered again as one that throws
    /// ([`Self::own_error`]).
    fn type_error_to(&mut self) -> Option<TyId> {
        if let Some((_, te)) = self.type_error_routed() {
            return Some(te);
        }
        let ends = |s: &super::Scope| {
            let kind = &s.kind;
            matches!(
                kind,
                ScopeKind::Try { .. } | ScopeKind::Uncaught | ScopeKind::CatchesNothing
            )
        };
        let one = self.cx.hir.types().one_error.is_some();
        if one && self.user_body && !self.dead() && !self.scopes.iter().any(ends) {
            let te = self.type_error_def().map(|(_, te)| te);
            _ = te.and_then(|te| self.own_error(Some(te)));
        }
        None
    }

    /// The call of std's `h`, which only throws a `TypeError`, with `args`: it ends the block.
    pub(super) fn call_type_error(&mut self, h: hir::DefId, args: Vec<Operand>, te: TyId) {
        let fid = self.cx.func_for(h, vec![]);
        let (ret, throws) = self.cx.call_sig(h, &[]);
        let throws = throws.or(Some(te));
        // The result it never gives is no temporary of the statement: every later exit of that
        // would drop it.
        self.push_scope(ScopeKind::Temps);
        self.finish_call(Callee::Func(fid), args, ret, throws);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.pop_scope();
    }

    /// `new TypeError(msg)`, its class type `te`: the constructor's other parameters (`options`)
    /// are left out.
    pub(super) fn type_error_new(&mut self, msg: &str, te: TyId) -> hir::Expr {
        let TyKind::Adt(def, _) = self.cx.kind(te) else {
            super::ice("`TypeError` is not a class")
        };
        let span = Span::DUMMY;
        let lit = |lit, ty| hir::Expr {
            kind: hir::ExprKind::Lit(lit),
            ty,
            span,
        };
        let str_ty = self.cx.intern(TyKind::Str);
        let mut args = vec![lit(hir::Lit::Str(msg.to_string()), str_ty)];
        if let Some(ctor) = self.cx.adt_def(def).ctor {
            // After `this` and the message.
            let rest = self.cx.fn_def(ctor).params.iter().skip(2);
            args.extend(rest.map(|p| lit(hir::Lit::Null, p.ty)));
        }
        hir::Expr {
            kind: hir::ExprKind::New {
                def,
                type_args: vec![].into(),
                args,
            },
            ty: te,
            span,
        }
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
        let c = self.str_lit(after);
        let c = self.operand_addr(c, Ty::Agg(STR_AGG));
        self.key_message_to(before, key, c)
    }

    /// [`Self::key_message`] with the string at address `after` at its end.
    pub(super) fn key_message_to(
        &mut self,
        before: &str,
        key: &Operand,
        after: Operand,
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
        let all = self.temp(s);
        let allp = self.addr(Place::local(all));
        hooks::str_concat(self, ty::Str::arg(abp), ty::Str::arg(after))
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
        let Some(te) = self.type_error_to() else {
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
        let args = vec![before, key.clone(), after];
        // The key is dropped on the error's way out.
        self.push_scope(ScopeKind::Block);
        if let Some(made) = made {
            let str_ty = self.cx.intern(TyKind::Str);
            self.own_place(Place::local(made), str_ty);
        }
        self.call_type_error(h, args, te);
        self.pop_scope();
        true
    }

    /// Can [`throw_type_error_text`](Self::throw_type_error_text) throw here?
    pub(super) fn throws_type_error_text(&mut self) -> bool {
        let hook = velt_common::std_hook!(text_type_error);
        self.type_error_routed().is_some() && self.cx.std_hook_live(hook).is_some()
    }

    /// `throw new TypeError(msg)` of the string `msg` (taken) held as `any`, made at run time, to
    /// the `catch` that takes it, ending the block; `false`, with nothing emitted, where none does.
    pub(super) fn throw_type_error_text(&mut self, msg: Place) -> bool {
        if self.cx.conversions_run_code() {
            return self.throw_text_by(velt_common::std_hook!(any_thrown_error), msg);
        }
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
        let hook = velt_common::std_hook!(text_type_error);
        let Some(h) = self.cx.std_hook_live(hook) else {
            return false;
        };
        // Read where the `any` holds it, unchecked: it was boxed here.
        let (any, str_ty) = (self.cx.any_ty(), self.cx.str_ty());
        self.push_scope(ScopeKind::Block);
        self.own_place(msg.clone(), any);
        let data = self.copy_to_temp(Operand::Copy(proj(&msg, Proj::Field(0))), Ty::Ptr);
        let held = self.any_value_place(data, str_ty);
        let text = self.clone_value(Operand::Copy(held), str_ty);
        let text = self.operand_addr(text, Ty::Agg(STR_AGG));
        self.call_type_error(h, vec![text], te);
        self.pop_scope();
        true
    }

    /// [`throw_type_error_text`](Self::throw_type_error_text) by the function `hook` of std.
    fn throw_text_by(&mut self, hook: &'static str, msg: Place) -> bool {
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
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
        let throws = self.cx.call_sig(h, &[]).1.or(Some(te));
        self.finish_call(Callee::Func(fid), vec![ba], unit, throws);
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
        self.uncaught_type_error(msg);
    }

    /// The `TypeError` of a value that has no text ([`Self::fault_type_error`]). Whether one of a type
    /// parameter's has is known for the instance alone, not when what throws is found: an instance
    /// that throws is no fault of that, and a pass more finds its callers. So it leaves std's functions
    /// too (`xs.toString()`), whose values are the program's.
    pub(super) fn no_text_error(&mut self, msg: &str) {
        let one = self.cx.hir.types().one_error.is_some();
        let instance = !self.user_body || !self.targs.is_empty();
        if one && instance && self.never_throws.is_some() && !self.dead() && !self.in_try() {
            self.cx.miss_instance();
            return self.uncaught_type_error(msg);
        }
        let routes = self.cast_routes;
        self.cast_routes |= one;
        self.fault_type_error(msg);
        self.cast_routes = routes;
    }

    /// Node's `Uncaught TypeError: …` report, and the end of the process and the block: also where
    /// there is no error to throw, as in a conversion's own code or a write's slot, which many places
    /// share (the report has no location then).
    pub(super) fn uncaught_type_error(&mut self, msg: &str) {
        let text = self.panic_lit(&format!("TypeError: {msg}"));
        let at = self.operand_addr(text, Ty::Agg(STR_AGG));
        self.uncaught_type_error_at(at);
    }

    /// [`Self::uncaught_type_error`] of the string at address `text` (`TypeError: …`), by std's
    /// `uncaughtFault`. In code that isn't the program's own a `catchUnwind` takes it as it does a
    /// failed check: one test that writes a wrong value doesn't end the others.
    pub(super) fn uncaught_type_error_at(&mut self, text: Operand) {
        if self.dead() {
            return;
        }
        let raise = velt_common::std_hooks::hook_index::panic_raise;
        if !self.user_body && self.cx.demands(raise) {
            return self.panic_call(text);
        }
        self.record_throw_loc();
        hooks::uncaught_fault(self, ty::Str::arg(text)).emit(self);
        self.exit_uncaught();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
    }

    /// The prelude's `TypeError` class and type, when the innermost `catch` of this function
    /// can hold one as it is typed. A module state initializer's scope, or none, stops the
    /// search: the error would leave the function, which it never does (module docs). So does
    /// a `catch` that takes nothing: an outer one would skip its body.
    pub(super) fn type_error_routed(&mut self) -> Option<(hir::DefId, TyId)> {
        if self.dead() || !(self.user_body || self.cast_routes) {
            return None;
        }
        // A `finally` block is lowered on each edge out of its `try`, with the scopes the edge
        // leaves still in place: they don't enclose its code (`left_by_edge`).
        let scopes = self.scopes.iter().enumerate().rev();
        let mut inside = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        let to = inside.find_map(|(_, s)| match &s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(*ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        });
        let to = match to {
            Some(to) => to,
            None if self.refusing || self.cx.hir.types().one_error.is_some() => {
                self.leaves_with_faults()
            }
            None => None,
        }?;
        let (d, te) = self.type_error_def()?;
        self.takes_error(to, te).then_some((d, te))
    }

    /// The error type of this function, where the `TypeError` of a write or a `delete` a proxy's
    /// trap refuses may leave it when no `catch` in it takes it: in a program that counts what the
    /// traps throw, where it is part of what a function throws (velt_sema `proxy_refusals.rs`,
    /// #5474). With one error type for all every fault may, out of a function found to throw
    /// (can_throw/ counts what is done with an `any`).
    pub(super) fn leaves_with_faults(&mut self) -> Option<TyId> {
        let throws = self.leaves_to()?;
        let any = self.cx.hir.types().one_error.is_some();
        (any || self.cx.trap_errors()).then_some(throws)
    }

    /// The prelude's `TypeError` class and its type (looked up once per program).
    pub(super) fn type_error_def(&mut self) -> Option<(hir::DefId, TyId)> {
        crate::lower::record::answer("type_error_def", (), |o| self.find_type_error_def(o))
    }

    fn find_type_error_def(&mut self, o: Overview<'_>) -> Option<(hir::DefId, TyId)> {
        let hir = self.cx.hir;
        let found = *self.cx.prelude_type_error.get_or_insert_with(|| {
            let name = velt_common::std_item!(prelude_error, "TypeError");
            (hir.all_defs(o).iter())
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
        if to == from || self.cx.is_dynamic(to) || self.is_every_error(to, from) {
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

    /// Is `to` the class every error is of, and `from` an `any` (what a call through one threw)?
    pub(super) fn is_every_error(&self, to: TyId, from: TyId) -> bool {
        self.cx.hir.types().one_error == Some(to)
            && self.cx.is_dynamic(from)
            && self.cx.is_class(to)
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
        // The message is dropped on the error's way out: the call that throws never returns.
        // In std's code too: a class given to `map` as its callback.
        let hook = velt_common::std_hook!(class_call_error);
        if !self.refusing_an_any(|lw| lw.throw_text_by(hook, out.clone())) {
            let str_ty = self.cx.intern(TyKind::Str);
            let msg = self.any_unbox(&out, any_ty, str_ty);
            let m = Place::local(self.copy_to_temp(msg, Ty::Agg(STR_AGG)));
            let ma = self.addr(m);
            self.panic_with_key("", &ma, "");
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(no);
    }
}

/// Takes the name of the class from the start of the text `e`: the error has it already.
fn without_class(e: &mut hir::Expr) {
    match &mut e.kind {
        hir::ExprKind::Call { args, .. } => args.first_mut().into_iter().for_each(without_class),
        hir::ExprKind::Lit(hir::Lit::Str(s)) => {
            if let Some(text) = s.strip_prefix("TypeError: ") {
                *s = text.to_string();
            }
        }
        _ => {}
    }
}
