//! Errors without unwinding. A throwing function returns `Result<ret, E>` through its
//! out-pointer (tag 0 = Ok, 1 = Err). `throw e` and failed calls to throwing functions route the
//! error to the innermost enclosing `try` handler (store into its slot, run the cleanup of the
//! scopes in between, jump), or propagate it by returning `Err`, converting it to the handler's
//! (or the function's) error type on the way (widen.rs). `finally` blocks are scopes that run
//! on every exit edge (drops.rs).

use std::rc::Rc;

use velt_sema::hir::{self, LocalId, TyId, TyKind};

use super::drops::Carried;
use super::error_exits::ExitTo;
use super::frozen_mark::UncaughtVia;
use super::operand::proj;
use super::{cint, ice, record, unit, Cx, FnLower, ScopeKind};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// Does a method of `Map` or `Set`, or an override of one, throw `err`?
    pub(in crate::lower) fn collection_method_throws(&self, err: TyId) -> bool {
        record::answer("collection_method_throws", err, |o| {
            self.hir.all_defs(o).iter().any(|d| {
                matches!(d, hir::Def::Fn(f) if f.throws == Some(err)
                    && velt_common::own_collections::is_collection_method(&f.name))
            })
        })
    }
}

impl FnLower<'_, '_> {
    /// Send an owned error value of concrete type `from` to the innermost handler or return it.
    pub(super) fn route_error(&mut self, err: Operand, from: TyId) {
        if self.dead() {
            return;
        }
        let handler = (self.scopes.iter().enumerate().rev())
            .filter(|(i, _)| !self.left_by_edge(*i))
            .find_map(|(i, s)| match s.kind {
                ScopeKind::Try { handler, slot, ty } => Some(Some((i, handler, slot, ty))),
                ScopeKind::Uncaught => Some(None),
                _ => None,
            });
        let to = match handler {
            Some(None) => return self.uncaught_error(err, from),
            Some(Some((_, _, _, ty))) => Some(ty),
            // What its type says, also where it was found to throw nothing (`own_error`).
            None => {
                if self.quiet {
                    self.cx.miss();
                }
                self.throws.or(self.never_throws)
            }
        };
        if self.of_own_collection(from, to) {
            return self.uncaught_error(err, from);
        }
        if let Some(Some((depth, handler, slot, ty))) = handler {
            // An `any` `JSON.stringify` threw as a fault, at a `catch` whose type takes only some
            // of its classes (frozen_mark.rs `frozen_fault`): any other is uncaught.
            let some = self.cx.hir.any_impl().is_some()
                && from == self.cx.any_ty()
                && !self.takes_error(ty, from);
            let err = match some {
                true => self.any_error_into(err, ty),
                false => self.widen_error(err, from, ty),
            };
            if self.dead() {
                return;
            }
            self.store(Place::local(slot), err);
            let carried = Carried {
                place: Place::local(slot),
                ty,
                tag: None,
                error: true,
            };
            if self.error_exit(depth + 1, ExitTo::Block(handler), &carried) {
                return;
            }
            self.emit_exit(depth + 1, Some(carried));
            self.goto(handler);
            return;
        }
        // An `any` a call through `any` threw, leaving a function whose error type does not hold
        // it (a method glue calls, which cannot throw: velt_sema `Ctx::kept_errors`; a clause
        // that leaves it out: `any_call_report`): an error of a class the type holds goes on
        // as one (the callee's own `throw`, in a union with the `any`), any other is reported
        // as uncaught, as in a program whose calls through `any` throw nothing.
        // So does what a proxy's trap threw while `JSON.stringify` wrote it (`json_fault`), and
        // what a promise rejects with that is held as an `any` (promise_payloads.rs).
        let kept = self.cx.hir.types().one_error.is_some();
        let leaves_any = (kept
            || self.cx.any_calls_throw()
            || self.cx.trap_errors()
            || !self.cx.rejecting.is_empty())
            && self.cx.hir.any_impl().is_some()
            && from == self.cx.any_ty();
        self.own_error(Some(from));
        let (err, from) = match leaves_any {
            true => match self.throws.map(|t| (t, self.takes_error(t, from))) {
                Some((_, true)) => (err, from),
                Some((t, false)) => (self.any_error_into(err, t), t),
                None => return self.uncaught_error(err, from),
            },
            false => (err, from),
        };
        if self.dead() {
            return;
        }
        let Some(to) = self.throws else {
            // C takes no error, and neither does glue, where any function may throw the one error
            // type of all. (A function's own code is lowered again where the answer was wrong.)
            let ends = |d: hir::DefId| self.cx.hir.ends_uncaught().contains(&d);
            let glue = self.never_throws.is_none() && self.cx.hir.types().one_error.is_some();
            let missed = |d| self.cx.missed.contains(&d);
            if glue || self.cx.cur_def.is_some_and(|d| ends(d) || missed(d)) {
                return self.uncaught_error(err, from);
            }
            let name = match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                Some(hir::Def::Fn(f)) => f.name.as_str(),
                _ => "?",
            };
            ice(format_args!(
                "error thrown outside a throwing function or try block (in `{name}`)"
            ))
        };
        let err = self.widen_error(err, from, to);
        let carried = self.write_err(err, to);
        if self.error_exit(0, ExitTo::Caller(None), &carried) {
            return;
        }
        let saved = self.save_throw_loc(0);
        self.emit_exit(0, Some(carried));
        self.restore_throw_loc(saved);
        self.error_return();
    }

    /// The function being lowered is `def<targs>`: what it throws.
    pub(super) fn set_throws(&mut self, def: hir::DefId, targs: &[TyId]) {
        self.throws = self.cx.fn_throws(def, targs);
        self.never_throws = match self.throws {
            Some(_) => None,
            None if self.cx.is_view_fn(def) => None,
            None => self.cx.type_throws(def, targs),
        };
        self.quiet = self.throws.is_some() && self.cx.quiet_closure(def, targs);
        self.asked_from = self.cx.user_site;
    }

    /// The error type of this function, for an error (of type `err` where that is known) that may
    /// leave it here. A function found to throw nothing (can_throw/) whose type says it throws
    /// such an error would lose it: it is lowered again as one that throws, with its callers
    /// (passes.rs), and what this pass makes of the error is not used.
    pub(super) fn own_error(&mut self, err: Option<TyId>) -> Option<TyId> {
        if let Some(says) = self.never_throws {
            if err.is_none_or(|e| self.takes_error(says, e)) {
                self.cx.miss();
            }
        }
        if self.quiet {
            self.cx.miss();
        }
        self.throws
    }

    /// With `VELT_CAN_THROW=why`: this function was found to throw nothing, and what `from` names
    /// can go nowhere in it.
    pub(super) fn say_lost(&self, from: &str) {
        let none = self.never_throws.is_some() || self.quiet;
        if none && super::can_throw::explains() {
            let name = |d| self.cx.fn_def(d).name.as_str();
            let of = self.cx.cur_def.map_or("?", name);
            eprintln!("can_throw: uncaught in {of}: {from}");
        }
    }

    /// [`own_error`](Self::own_error) for a question: would such an error leave the function? With
    /// one error type for every function the type doesn't say, and what is found is the answer.
    pub(super) fn may_leave(&mut self, err: Option<TyId>) -> Option<TyId> {
        match self.cx.hir.types().one_error {
            Some(_) => self.leaves_to(),
            None => self.own_error(err),
        }
    }

    /// The error type of this function, where it was found to throw: not that of an async function
    /// whose promise has room for an error, for others of its type, but which never rejects.
    pub(super) fn leaves_to(&self) -> Option<TyId> {
        self.throws
            .filter(|_| self.never_throws.is_none() && !self.quiet)
    }

    /// Is `from` an error only a program's override of a method of `Map` or `Set` throws, in a std
    /// function that calls the method on a collection of its own? By the method's type the call may
    /// throw it, but no override runs, and `to`, where errors go here, leaves it out (velt_common
    /// `calls_own_collection`).
    fn of_own_collection(&mut self, from: TyId, to: Option<TyId>) -> bool {
        let std = matches!(self.cx.cur_def.map(|d| self.cx.hir.def(d)), Some(hir::Def::Fn(f))
            if f.name.starts_with("std/"));
        // The one error type of all is every function's: it doesn't tell an override's error.
        let one = self.cx.hir.types().one_error == Some(from);
        std && !one
            && !to.is_some_and(|t| self.takes_error(t, from))
            && self.cx.collection_method_throws(from)
    }

    /// An error that leaves a module state initializer (`ScopeKind::Uncaught`): print
    /// `Uncaught …` and end the process with 1.
    pub(super) fn uncaught_error(&mut self, err: Operand, from: TyId) {
        if self.throws.is_none() {
            self.say_lost("an error reported as uncaught");
        }
        let vt = self.cx.ty(from);
        let place = |lw: &mut Self, err| match vt {
            Ty::Unit => Place::local(lw.temp(Ty::U8)),
            _ => Place::local(lw.copy_to_temp(err, vt)),
        };
        // Out of line: a frozen write's error (frozen_mark.rs `frozen_fault`), and every error where
        // all have one type (it may arrive as an `any` too): one may come after almost every call,
        // and written out at each, the report was half of a large program.
        // Not of a module-level value's initializer that a reload runs again: that one goes on after
        // the report, in its own code ([`Self::exit_initializer`]).
        let one = self.cx.hir.types().one_error.is_some() && !self.in_module_slot;
        if one || self.uncaught_glue != UncaughtVia::Inline {
            // (Nor does one get here that the program threw: can_throw/ says so of this function.)
            let std = self.uncaught_glue == UncaughtVia::StdErrorGlue
                || self.leaves_to().is_none() && !self.in_try() && !self.user_throws();
            if std && from == self.cx.any_ty() {
                let p = place(self, err);
                return self.uncaught_std_error(p);
            }
            // Transfer the owned object itself to the report. Taking its address here
            // would give every error exit a separate stack slot for the pointer.
            let arg = match vt {
                Ty::Ptr => err,
                _ => {
                    let p = place(self, err);
                    self.addr(p)
                }
            };
            let f = self
                .cx
                .func(super::Work::Glue(super::glue::Glue::Uncaught, from));
            return self.call(vir::Callee::Func(f), vec![arg], None, true);
        }
        // What the report itself calls may throw by its type: that is reported by a call, not by
        // another report written out here.
        let via = std::mem::replace(&mut self.uncaught_glue, UncaughtVia::Glue);
        let p = place(self, err);
        self.report_uncaught(&p, from);
        if vt != Ty::Unit {
            self.drop_glue(p, from);
        }
        self.exit_initializer();
        self.uncaught_glue = via;
    }

    /// `uncaught(e)` (`Intrinsic::Uncaught`): [`Self::uncaught_error`] of `e`, by the glue of its
    /// type, and nothing after it.
    pub(super) fn uncaught_value(&mut self, e: &hir::Expr) -> Operand {
        let v = self.consume(e);
        if self.dead() {
            return unit();
        }
        let t = self.sub(e.ty);
        let via = std::mem::replace(&mut self.uncaught_glue, UncaughtVia::Glue);
        self.uncaught_error(v, t);
        self.uncaught_glue = via;
        if !self.dead() {
            self.terminate(vir::Terminator::Unreachable);
        }
        unit()
    }

    /// Write `Err(err)` through the out-pointer (`ret_ty` is the declared or implied Result), an
    /// error of type `ty`: where it is now.
    fn write_err(&mut self, err: Operand, ty: TyId) -> Carried {
        let rty = match self.throws {
            Some(e) => {
                let ret = self.ret_ty.unwrap_or_else(|| ice("ret"));
                self.cx.intern(TyKind::Result(ret, e))
            }
            None => self.ret_ty.unwrap_or_else(|| ice("ret")),
        };
        let rv = self.cx.ty(rty);
        let out = self
            .out_ptr
            .unwrap_or_else(|| ice("Err return without out-pointer"));
        let base = proj(&Place::local(out), Proj::Deref(rv));
        let tag = proj(&base, Proj::Field(0));
        self.assign(tag.clone(), Rvalue::Use(cint(1, Ty::U8)));
        let ev = self.cx.view(rty, 1);
        let place = proj(&proj(&base, Proj::Cast(ev)), Proj::Field(1));
        let mut ty = ty;
        if self.cx.aggs[ev.0 as usize].fields.len() > 1 {
            self.store(place.clone(), err);
        } else {
            // Nothing is stored of an error without a value.
            ty = self.cx.intern(TyKind::Unit);
        }
        Carried {
            place,
            ty,
            tag: Some((tag, 1)),
            error: true,
        }
    }

    pub(super) fn throw(&mut self, inner: &hir::Expr) -> Operand {
        let from = self.sub(inner.ty);
        let v = self.consume(inner);
        if matches!(self.cx.kind(from), TyKind::Never) {
            // A generic `throw e` instantiated with `E = never`: no such value exists.
            if !self.dead() {
                self.terminate(vir::Terminator::Unreachable);
            }
            return unit();
        }
        if self.hands_on_error(inner) {
            self.throw_on(v, from);
        } else {
            self.throw_made(v, from);
        }
        unit()
    }

    /// `throw` of the new error `v` of type `from`, from here.
    pub(super) fn throw_made(&mut self, v: Operand, from: TyId) {
        self.record_throw_loc();
        self.throw_on(v, from);
    }

    fn throw_on(&mut self, v: Operand, from: TyId) {
        if !self.throw_fault(&v, from) {
            self.route_error(v, from);
        }
    }

    /// `throw e` of a `catch` variable that holds the `TypeError` of one of Velt's own checks
    /// (velt_sema `body/expr/rethrow.rs`), where neither the `catch` around it nor the function
    /// takes one: thrown again it is what the check throws there (any_not_fn.rs), the uncaught
    /// error Node reports, after the `finally` blocks it leaves. Any other error `v` of type
    /// `from` holds goes where a `throw` of it does. `false`, with nothing emitted, for any
    /// other `throw`.
    fn throw_fault(&mut self, v: &Operand, from: TyId) -> bool {
        if self.dead() {
            return false;
        }
        let Some((_, te)) = self.type_error_def() else {
            return false;
        };
        let members = match self.cx.is_union(from) {
            true => self.union_members(from),
            false => vec![from],
        };
        if !members.contains(&te) || members.iter().all(|&m| self.thrown_taken(m)) {
            return false;
        }
        if from == te {
            self.uncaught_fault(v.clone(), te);
            return true;
        }
        let vt = self.cx.ty(from);
        let src = Place::local(self.copy_to_temp(v.clone(), vt));
        // One nothing here takes is the check's, or one a test before the `throw` ruled out.
        self.for_each_member(&src, from, |lw, payload, m| match lw.thrown_taken(m) {
            true => lw.route_error(payload, m),
            false => lw.uncaught_fault(payload, m),
        });
        true
    }

    /// Does the innermost `catch` here, or the function's error type where there is none, take
    /// an error of type `e`?
    fn thrown_taken(&mut self, e: TyId) -> bool {
        let scopes = self.scopes.iter().enumerate().rev();
        let mut inside = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        let to = inside.find_map(|(_, s)| match &s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(*ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        });
        let to = to.unwrap_or_else(|| self.may_leave(Some(e)));
        to.is_some_and(|to| self.takes_error(to, e))
    }

    /// Report the owned error `err` of type `ty` as uncaught, after what leaving the function
    /// runs.
    fn uncaught_fault(&mut self, err: Operand, ty: TyId) {
        let vt = self.cx.ty(ty);
        let held = Operand::Copy(Place::local(self.copy_to_temp(err, vt)));
        self.emit_drops_from(0);
        if !self.dead() {
            self.uncaught_error(held, ty);
        }
    }

    /// Is `inner` (a `throw`'s operand) the error a call's guard caught from a default of an
    /// async function (velt_sema `async_defaults.rs`, the local `<default error>`)? Its `throw`
    /// hands that error on to the call's promise: the location the default's own throw recorded
    /// stays, so an uncaught report names it, as it names a body's throw.
    fn hands_on_error(&self, inner: &hir::Expr) -> bool {
        // The value thrown, or a share of it (a capture the closure only reads).
        let inner = match &inner.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => inner,
        };
        let hir::ExprKind::Local(l, _) = inner.kind else {
            return false;
        };
        let name = (self.info.get(l.0 as usize))
            .and_then(|i| i.vir)
            .and_then(|v| self.locals.get(v.0 as usize))
            .and_then(|d| d.name.as_deref());
        name == Some("<default error>")
    }

    /// Remember where the error being thrown now came from, for an `Uncaught …` report
    /// (std's `setThrownAt`; only when lowering with source locations). A throw inside the
    /// standard library clears the location instead: the user code that called into the
    /// standard library fills in its call site ([`FnLower::fill_throw_loc`]).
    pub(super) fn record_throw_loc(&mut self) {
        if self.cx.locs.is_none() || self.dead() {
            return;
        }
        let tracked = self.panic_loc() == Some(super::srcloc::ARG_LOC);
        let at = if self.in_std() || !tracked && self.panic_suffix().is_empty() {
            cint(0, Ty::Ptr)
        } else {
            self.panic_at()
        };
        self.set_thrown_at(at);
    }

    /// The thread's throw location (std/lang/hooks/uncaught.velt `thrownAt`): a `Ptr` local
    /// holding a static string's address, or null for none.
    pub(super) fn thrown_at(&mut self) -> vir::Local {
        let p = self.temp(Ty::Ptr);
        super::hook_calls::thrown_at(self).emit_to(self, Place::local(p));
        p
    }

    /// Makes `at` (a static string's address, or null) the thread's throw location (std's
    /// `setThrownAt`). `at` is the call's own operand: `velt dev`'s fingerprint leaves out a
    /// call's argument, not a temporary computed before it (fingerprint.rs).
    fn set_thrown_at(&mut self, at: Operand) {
        use super::hook_calls::{self as hooks, ty, HookTy};
        hooks::set_thrown_at(self, ty::OrNull::<ty::Ptr>::arg(at)).emit(self);
    }

    /// Before the `finally` blocks of scopes `depth..` run on the way out of an error: the
    /// location of that error, which a `throw` caught inside one of them would overwrite (the
    /// per-thread slot holds only the last throw). `None` when no `finally` runs or without
    /// source locations. The saved location is a local, so it survives an `await` in the
    /// `finally`, after which the task may run on another thread.
    pub(super) fn save_throw_loc(&mut self, depth: usize) -> Option<vir::Local> {
        if self.cx.locs.is_none() || self.dead() {
            return None;
        }
        if !self.exit_runs_finally(depth) {
            return None;
        }
        Some(self.thrown_at())
    }

    /// After the `finally` blocks: put back the location [`FnLower::save_throw_loc`] saved.
    pub(super) fn restore_throw_loc(&mut self, saved: Option<vir::Local>) {
        if let Some(p) = saved {
            if !self.dead() {
                self.set_thrown_at(Operand::Copy(Place::local(p)));
            }
        }
    }

    /// Where the error just claimed from a promise was thrown (its claim made it this thread's
    /// location), held in a local for [`FnLower::raise_held_loc`] while the error waits to be
    /// raised: other code may throw on this thread meanwhile, or the task go on on another one.
    /// `None` without source locations.
    pub(super) fn hold_throw_loc(&mut self) -> Option<vir::Local> {
        if self.cx.locs.is_none() || self.dead() {
            return None;
        }
        Some(self.thrown_at())
    }

    /// Before raising the error whose location [`FnLower::hold_throw_loc`] held: that location
    /// again, or this site's when it held none (as [`FnLower::record_throw_loc`]).
    pub(super) fn raise_held_loc(&mut self, held: Option<vir::Local>) {
        let Some(p) = held else {
            return self.record_throw_loc();
        };
        if self.dead() {
            return;
        }
        let none = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                vir::BinOp::Eq,
                Operand::Copy(Place::local(p)),
                cint(0, Ty::Ptr),
            ),
        );
        let (site, kept, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(none, site, kept);
        self.switch_to(site);
        self.record_throw_loc();
        self.goto(done);
        self.switch_to(kept);
        self.set_thrown_at(Operand::Copy(Place::local(p)));
        self.goto(done);
        self.switch_to(done);
    }

    /// On the error path of a call in user code: if the error came out of the standard library
    /// (no location recorded), report this call site as where it was thrown.
    pub(super) fn fill_throw_loc(&mut self) {
        if self.cx.locs.is_none() || self.dead() || self.in_std() {
            return;
        }
        let tracked = self.panic_loc() == Some(super::srcloc::ARG_LOC);
        if !tracked && self.panic_suffix().is_empty() {
            return;
        }
        let at = match self.cast_fail.loc {
            Some(held) => Operand::Copy(Place::local(held)),
            None => self.panic_at(),
        };
        use super::hook_calls::{self as hooks, ty, HookTy};
        hooks::fill_thrown_at(self, ty::OrNull::<ty::Ptr>::arg(at)).emit(self);
    }

    pub(super) fn try_stmt(
        &mut self,
        body: &hir::Block,
        catch: Option<&(Option<LocalId>, hir::Block)>,
        finally: Option<&hir::Block>,
    ) {
        if let Some(fin) = finally {
            self.push_scope(ScopeKind::Finally(Some(Rc::new(fin.clone()))));
        }
        let after = self.new_block();
        match catch {
            Some((local, handler)) => self.try_catch(body, *local, handler, after),
            None => {
                self.block(body);
                self.goto(after);
            }
        }
        self.switch_to(after);
        if finally.is_some() {
            self.pop_scope();
        }
    }

    fn try_catch(
        &mut self,
        body: &hir::Block,
        local: Option<LocalId>,
        handler: &hir::Block,
        after: vir::BlockId,
    ) {
        // Sema gives the handler a local whenever something can be caught.
        let err_ty = local.map(|l| self.info[l.0 as usize].ty);
        let err_ty = self.cx.error_ty(err_ty);
        let Some(err_ty) = err_ty else {
            self.push_scope(ScopeKind::CatchesNothing);
            self.block(body);
            self.pop_scope();
            self.goto(after);
            return;
        };
        let vt = self.cx.ty(err_ty);
        let slot = self.new_local(vt, Some("caught".into()));
        let handler_bb = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler: handler_bb,
            slot,
            ty: err_ty,
        });
        self.block(body);
        self.pop_scope();
        self.goto(after);
        self.switch_to(handler_bb);
        self.push_scope(ScopeKind::Block);
        match local.and_then(|l| self.local_target(l).map(|p| (l, p))) {
            Some((l, p)) => {
                if self.info[l.0 as usize].cell && !self.dead() {
                    // A caught error a closure assigns: a new cell for it (cells.rs).
                    self.new_cell(l);
                }
                self.store(p, Operand::Copy(Place::local(slot)));
                if self.info[l.0 as usize].droppable && !self.dead() {
                    self.mark_init(l);
                    self.register_local_drop(l);
                }
            }
            None => self.drop_glue(Place::local(slot), err_ty),
        }
        // The handler's statements are lowered here, not through `block`.
        self.note_scope_ends(handler, false);
        for (i, s) in handler.stmts.iter().enumerate() {
            self.note_spread_reads(s, (&handler.stmts[i + 1..], handler.value.as_deref()));
            self.stmt(s);
        }
        if let Some(v) = &handler.value {
            self.expr_stmt(v);
        }
        self.pop_scope();
        self.goto(after);
    }

    /// `Bool` operand: is the option value at `p` (of concrete type `opt`) non-null?
    pub(super) fn option_is_some(&mut self, p: &Place, opt: TyId) -> Operand {
        match self.cx.ty(opt) {
            Ty::Ptr => self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(vir::BinOp::Ne, Operand::Copy(p.clone()), cint(0, Ty::Ptr)),
            ),
            Ty::Bool => self.rvalue_temp(Ty::Bool, Rvalue::Use(Operand::Copy(p.clone()))),
            _ => self.rvalue_temp(
                Ty::Bool,
                Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))),
            ),
        }
    }
}
