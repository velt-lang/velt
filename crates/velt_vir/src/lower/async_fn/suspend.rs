//! `await` inside a poll function. Every suspension `k` gets a resume block (dispatch case `k`)
//! and a cancel block (case `DROP_BIT | k`):
//!
//! ```text
//!   <start the child>            ; embedded state init / take the heap future
//!   goto resume_k
//! resume_k:
//!   r = poll(child, cx)          ; child$poll / child->poll(child, cx)
//!   if r == 0 { state.tag = k; return 0 }
//!   <move the result out>        ; + child->drop(child) for heap futures
//! cancel_k:
//!   <drop the child>; <drop everything the scopes own>; return 0
//! ```
//!
//! - a direct call of a compiled async function embeds the child state (a VIR local that the
//!   spill pass moves into this state) — no allocation, except in a loop of a program `velt dev`
//!   runs (`awaits_anew`);
//! - `yieldNow()` calls the executor's `schedYield(cx)` and
//!   suspends once; the record it returns (its token) is kept across the suspension, handed to
//!   `schedYieldReady(cx, record)` when it resumes, and to `schedYieldDrop` by its cancel
//!   (#3687);
//! - an async generator's resume and close poll its state (generator.rs);
//! - anything else is a promise value (`VeltFut*`: rt leaf futures, join handles, boxed
//!   promises), polled through its header (raw_memory.rs `fut_poll_call`), result at `+16`.

use velt_sema::hir::{self, DefId, Intrinsic, PassMode, TyId, TyKind, UseMode};

use std::rc::Rc;

use super::AsyncInfo;
use crate::atomic::{AtomicCall, Order};
use crate::lower::arg_moves::PartArg;
use crate::lower::cleanup::Awaited;
use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::record::Overview;
use crate::lower::record::{self, Say as _};
use crate::lower::sequence::Later;
use crate::lower::state::{Scope, ScopeKind};
use crate::lower::{cint, unit, FnLower, Work};
use crate::vir::{self, BinOp, BlockId, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `await inner` (a promise-typed expression). A promise that never gives a value
    /// (`Promise<never>`: `await stop()`) only rejects: nothing after the `await` runs on its
    /// value's path, as after a call of a `never` function, so a join's other arm alone gives
    /// the value (`ok ? 3 : await stop()`, `v ?? await stop()`; #4357).
    pub(in crate::lower) fn await_expr(&mut self, inner: &hir::Expr) -> Operand {
        // An unset promise field is read where it is awaited: tested (unset_reads.rs).
        self.note_unset_deref(inner);
        let v = self.await_value(inner);
        if self.dead() {
            return v;
        }
        let pty = self.sub(inner.ty);
        let never = matches!(self.cx.kind(pty), TyKind::Promise(t, _) if self.cx.is_never(t));
        if never {
            self.terminate(Terminator::Unreachable);
            return unit();
        }
        v
    }

    fn await_value(&mut self, inner: &hir::Expr) -> Operand {
        if self.dead() {
            return unit();
        }
        if let hir::ExprKind::Call { callee, args } = &inner.kind {
            match callee {
                // A method of a proxiable class goes through `call_def`, which checks for a
                // proxy receiver with a `get` trap (proxy_method.rs).
                hir::Callee::Def(d, targs)
                    if self.cx.is_async_fn(*d) && !self.proxiable_receiver(*d, args) =>
                {
                    let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
                    let anew = self.awaits_anew(*d);
                    if !anew || self.told_of_swaps(*d, &targs) {
                        if let Some(info) = self.cx.async_info(*d, &targs) {
                            return self.await_child(*d, targs, info, args, anew);
                        }
                    }
                }
                hir::Callee::Intrinsic(Intrinsic::YieldNow) => return self.await_yield(),
                hir::Callee::Intrinsic(Intrinsic::AsyncGeneratorResume) => {
                    return self.agen_resume(&args[0]);
                }
                hir::Callee::Intrinsic(Intrinsic::AsyncGeneratorReturn) => {
                    let pty = self.sub(inner.ty);
                    let r = self.cx.promise_result(pty);
                    let flag = matches!(self.cx.kind(r), TyKind::Bool);
                    return self.agen_close(&args[0], flag);
                }
                hir::Callee::Intrinsic(Intrinsic::PromiseAll) => {
                    let arg = match args.as_slice() {
                        [a] => Some(a.unpacked()),
                        _ => None,
                    };
                    if let Some(hir::ExprKind::ArrayLit(es)) = arg.as_ref().map(|a| &a.kind) {
                        if !es.is_empty() {
                            let pty = self.sub(inner.ty);
                            return self.await_all_inline(es, pty);
                        }
                    }
                    if let [ps] = args.as_slice() {
                        let pty = self.sub(inner.ty);
                        return self.await_all_runtime(ps, pty);
                    }
                }
                _ => {}
            }
        }
        if let Some(v) = self.await_any_promise_cast(inner) {
            return v;
        }
        let pty = self.sub(inner.ty);
        if let Some(leaf) = self.awaited_leaf(inner, pty) {
            self.raw_leaf = true;
            let fut = self.take_promise(inner);
            return self.await_heap(fut, leaf);
        }
        let calm = self.calm_call(inner);
        let fut = self.take_promise(inner);
        self.await_heap_of(fut, pty, calm)
    }

    /// A fresh suspension: its tag and (reachable) resume block.
    pub(super) fn suspension(&mut self) -> (i128, BlockId) {
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        let a = self.actx();
        let k = a.next_tag;
        a.next_tag += 1;
        a.cases.push((k, b));
        (k, b)
    }

    /// The cancel block of suspension `k`: `drop_child`, then every scope's drops.
    fn cancel_block(&mut self, k: i128, drop_child: Awaited) {
        let saved = self.cur;
        let d = self.new_block();
        self.live[d.0 as usize] = true;
        self.switch_to(d);
        drop_child(self);
        self.cancel_exit();
        self.switch_to(saved);
        self.cancel_cases(k, d);
        self.poll_started_first(k, drop_child);
    }

    /// A call to the prelude's `topLevelAwaitAt(site)` from user code: the mark velt_sema puts
    /// before each top-level `await`, lowered to nothing but [`FnLower::tla_site`]. Matched by
    /// `DefId` ([`super::super::Cx::tla_mark`]), so a user function of the same name is an
    /// ordinary call.
    pub(in crate::lower) fn is_tla_marker(&mut self, d: DefId) -> bool {
        self.cx.tla_mark() == Some(d) && !self.in_std()
    }

    /// The top level suspends at the `await` marked last: the executor's `schedTlaAt(site)`
    /// (sched.velt), on the suspending path only, so an `await` that goes straight on costs
    /// nothing.
    fn tla_suspends(&mut self) {
        if let Some(span) = self.tla_site {
            let site = self.source_location(span);
            let a = self.operand_addr(site, Ty::Agg(crate::vir::STR_AGG));
            hooks::sched_tla_at(self, ty::Str::arg(a)).emit(self);
        }
    }

    /// After polling the child (`r`: u32): suspend if pending, else continue when ready.
    pub(super) fn after_poll(
        &mut self,
        k: i128,
        r: Operand,
        drop_child: impl for<'a, 'b, 'c> Fn(&'c mut FnLower<'a, 'b>) + 'static,
    ) {
        let drop_child: Awaited = Rc::new(drop_child);
        let (pend, ready) = (self.new_block(), self.new_block());
        let pending = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, r, cint(0, Ty::U32)));
        self.branch(pending, pend, ready);
        self.switch_to(pend);
        self.tla_suspends();
        self.set_tag(k);
        self.terminate(Terminator::Return(cint(0, Ty::U32)));
        self.cancel_block(k, drop_child);
        self.switch_to(ready);
    }

    /// Arguments of a compiled async call, as the values its state stores (owned/copied values,
    /// pointers for borrowed aggregates); `None` for `void` arguments.
    pub(super) fn async_args(
        &mut self,
        args: &[hir::Expr],
        modes: &[PassMode],
    ) -> Vec<Option<Operand>> {
        let mut pending: Vec<Place> = vec![];
        let out = self.async_args_held(args, modes, Later::default(), &mut pending);
        // The call's state takes them now.
        for p in pending {
            self.take_temp(&p);
        }
        out
    }

    /// `async_args` with `after` what code evaluated after the call may do (a later element of an
    /// inline `Promise.all`): the owned values stay the scope's, in `pending`, until the caller
    /// takes them, so a throw before then drops them.
    pub(super) fn async_args_held(
        &mut self,
        args: &[hir::Expr],
        modes: &[PassMode],
        after: Later,
        pending: &mut Vec<Place>,
    ) -> Vec<Option<Operand>> {
        let mut out = vec![];
        let later = self.later_each(args);
        // Owned arguments moving a part of a local a later one reads (#4779, arg_moves.rs).
        let parts = self.part_moves_read_later(args);
        let mut deferred = vec![];
        let mut never = vec![];
        for (i, ((a, mode), later)) in args.iter().zip(modes).zip(later).enumerate() {
            if self.never_arg(a, &mut never) {
                out.push(None);
                continue;
            }
            let later = later.or(after);
            let how = match (mode, parts[i]) {
                (PassMode::Owned, Some(l)) => self.part_arg(args, i, l, later, false),
                _ => PartArg::Here,
            };
            if how == PartArg::Deferred {
                deferred.push(i);
                out.push(None);
                continue;
            }
            let shared = how == PartArg::Shared;
            let v = self.async_arg(a, *mode, &args[i + 1..], later, shared, pending);
            out.push(v);
        }
        for i in deferred {
            out[i] = self.async_arg(&args[i], modes[i], &[], after, false, pending);
        }
        self.keep_never(never);
        out
    }

    /// One argument of `async_args_held`, with `rest` the arguments after it and `later` what
    /// they and the code after the call may do; `shared`: the part it moves is shared instead
    /// (arg_moves.rs).
    fn async_arg(
        &mut self,
        a: &hir::Expr,
        mode: PassMode,
        rest: &[hir::Expr],
        later: Later,
        shared: bool,
        pending: &mut Vec<Place>,
    ) -> Option<Operand> {
        let t = self.vty(a.ty);
        match (t, mode) {
            (Ty::Unit, _) => {
                self.expr(a);
                None
            }
            (Ty::Agg(_), PassMode::Borrow) => {
                let v = self.expr_held(a, later);
                Some(self.operand_addr(v, t))
            }
            (Ty::Agg(_), PassMode::BorrowMut) => {
                let v = self.expr(a);
                Some(self.operand_addr(v, t))
            }
            (Ty::Agg(_), _) => {
                let v = match shared {
                    true => self.consume_shared(a),
                    false => self.consume(a),
                };
                let tmp = Place::local(self.copy_to_temp(v, t));
                // Also a copy with a counted tuple in it, whose share the state holds.
                if mode == PassMode::Owned || self.needs_drop(a.ty) {
                    self.pending_owned(tmp.clone(), a.ty, later, pending);
                }
                Some(Operand::Copy(tmp))
            }
            (_, m) if m == PassMode::Owned || m == PassMode::Copy && self.needs_drop(a.ty) => {
                let v = match shared {
                    true => self.consume_shared(a),
                    false => {
                        let view = self.converted_early(a, rest);
                        self.view_widened(view, |lw| lw.consume(a))
                    }
                };
                let v = self.hold_owned(v, a.ty, later);
                Some(self.pending_scalar(v, a.ty, later, pending))
            }
            _ => Some(self.expr_held(a, later)),
        }
    }

    /// Must an `await` here of the program's async function `def` call the version there is by then?
    /// In a loop of a program that `velt dev` runs: the caller may never return (`main`'s
    /// `while (true)`), and its code holds the layout of `def`'s state and the address of its poll
    /// function, both of the version it was compiled with. Once functions were swapped, a round
    /// calls the function through its entry, as a promise value, and starts what an edit made of
    /// it (#6897). Until then the state is embedded as anywhere else ([`Self::told_of_swaps`]).
    pub(super) fn awaits_anew(&self, def: DefId) -> bool {
        let in_loop = |s: &Scope| matches!(s.kind, ScopeKind::Loop { .. });
        self.cx.jit
            && (self.loop_conds > 0 || self.scopes.iter().any(in_loop))
            && !self.cx.in_std(self.cx.fn_def(def))
            && !self.in_std()
    }

    /// Does this body know at an `await` of `def` whether functions were swapped since it began
    /// ([`Self::note_swaps`]), and can it call `def` with the values its state would store? Not
    /// where the entry takes a parameter another way or makes a copy of its own: such a call goes
    /// through the entry every time.
    fn told_of_swaps(&mut self, def: DefId, targs: &[TyId]) -> bool {
        let f = self.cx.fn_def(def);
        self.asyncx.as_ref().is_some_and(|a| a.swaps.is_some())
            && f.captures.is_empty()
            && (f.params.iter()).all(|p| {
                let ty = self.cx.subst(p.ty, targs);
                self.rest_tuple_of(def, f, p).is_none()
                    && self.cx.reg_param(def, ty, p.mode).is_none()
                    && !(p.mode == PassMode::Copy && self.cx.tracked(ty))
            })
    }

    /// At the start of an async function of the program that awaits, in `velt dev`: how many swaps
    /// there were ([`crate::tls::SWAPS_WORD`]). The code of a call made after a swap refers to
    /// that swap's versions, so only a swap from here on makes it old.
    pub(super) fn note_swaps(&mut self, f: &hir::FnDef, awaits: bool) {
        if !self.cx.jit || !awaits || self.cx.in_std(f) {
            return;
        }
        let now = self.swaps_now();
        let at = self.copy_to_temp(now, Ty::U64);
        self.actx().swaps = Some(at);
    }

    fn swaps_now(&mut self) -> Operand {
        let word = Operand::Const(vir::Const::Static(self.cx.swaps_word()), Ty::Ptr);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Acquire,
        };
        self.atomic_call(load, vec![word])
    }

    /// `await f(args)` with `f` compiled: the child state is embedded in this state. `anew`: only
    /// while no function was swapped since this body began; then `f`'s entry is called
    /// ([`Self::awaits_anew`]).
    fn await_child(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        info: AsyncInfo,
        args: &[hir::Expr],
        anew: bool,
    ) -> Operand {
        let f = self.cx.fn_def(def);
        let modes: Vec<PassMode> = f.params.iter().map(|p| p.mode).collect();
        let vals = self.async_args(args, &modes);
        if self.dead() {
            return unit();
        }
        let ret = self.cx.async_result(f);
        let ret = self.cx.subst(ret, &targs);
        let throws = self.cx.fn_throws(def, &targs);
        // Its promise fulfills, whatever others of its type do.
        let calm = throws.is_some() && !self.cx.body_throws(def);
        let at = self.asyncx.as_ref().and_then(|a| a.swaps);
        let Some(at) = at.filter(|_| anew) else {
            let sp = self.poll_child(def, targs, &info, vals, ret, throws);
            return self.take_result(sp, ret, throws, calm);
        };
        let held = match throws {
            Some(e) => self.cx.intern(TyKind::Result(ret, e)),
            None => ret,
        };
        let vt = self.cx.ty(held);
        let raw = (vt != Ty::Unit).then(|| self.temp(vt));
        let now = self.swaps_now();
        let same = Rvalue::Binary(BinOp::Eq, now, Operand::Copy(Place::local(at)));
        let same = self.rvalue_temp(Ty::Bool, same);
        let (embedded, called, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(same, embedded, called);
        self.switch_to(called);
        let entry = self.cx.func(Work::Fn(def, targs.clone()));
        let mut given = vec![];
        for (p, v) in f.params.iter().zip(&vals) {
            let Some(v) = v.clone() else { continue };
            let ty = self.cx.subst(p.ty, &targs);
            let by_ref = matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut);
            given.push(match self.cx.ty(ty) {
                t @ Ty::Agg(_) if !by_ref => self.operand_addr(v, t),
                _ => v,
            });
        }
        let fut = self.temp(Ty::Ptr);
        self.call(
            vir::Callee::Func(entry),
            given,
            Some(Place::local(fut)),
            false,
        );
        let slot = self.poll_heap(Operand::Copy(Place::local(fut)), held);
        if let (Some(raw), Some(slot)) = (raw, slot) {
            let v = Operand::Copy(Place::local(slot));
            self.assign(Place::local(raw), Rvalue::Use(v));
        }
        self.goto(done);
        self.switch_to(embedded);
        let sp = self.poll_child(def, targs, &info, vals, ret, throws);
        if let Some(raw) = raw {
            let base = self.operand_place(sp, Ty::Ptr);
            let v = Operand::Copy(proj(&base, Proj::Deref(vt)));
            self.assign(Place::local(raw), Rvalue::Use(v));
        }
        self.goto(done);
        self.switch_to(done);
        match (raw, throws) {
            (Some(raw), Some(e)) => self.awaited_result(raw, ret, e, calm),
            (Some(raw), None) => self.owned_result(Some(raw), ret),
            (None, _) => unit(),
        }
    }

    /// The state of `def` made of `vals` in this one and polled until it settled: its address, the
    /// result at its start.
    fn poll_child(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        info: &AsyncInfo,
        vals: Vec<Option<Operand>>,
        ret: TyId,
        throws: Option<TyId>,
    ) -> Operand {
        let child = self.temp(Ty::Agg(info.state));
        self.init_state(info, &Place::local(child), vals, false);
        if let Some(a) = self.asyncx.as_mut() {
            a.awaited.push(child);
        }
        let drop_fn = self.cx.func(Work::AsyncDrop(def, targs));
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let sp = self.addr(Place::local(child));
        let r = self.temp(Ty::U32);
        let cx = self.poll_cx();
        let callee = vir::Callee::Func(info.poll);
        let drop_child: Awaited = Rc::new(move |lw| {
            let sp = lw.addr(Place::local(child));
            lw.call(vir::Callee::Func(drop_fn), vec![sp], None, false);
        });
        self.awaiting(drop_child.clone(), |lw| {
            lw.call(callee, vec![sp.clone(), cx], Some(Place::local(r)), false);
        });
        self.after_poll(k, Operand::Copy(Place::local(r)), move |lw| drop_child(lw));
        // The child's promise settled: one step before the caller goes on, as in Node.
        let stepped = self.await_step(move |lw| {
            let held = match throws {
                Some(e) => lw.cx.intern(TyKind::Result(ret, e)),
                None => ret,
            };
            let sp = lw.addr(Place::local(child));
            let base = lw.operand_place(sp, Ty::Ptr);
            let vt = lw.cx.ty(held);
            if vt != Ty::Unit {
                lw.drop_glue(proj(&base, Proj::Deref(vt)), held);
            }
        });
        // After a step the address is taken again (the state may have been polled anew).
        match stepped {
            true => self.addr(Place::local(child)),
            false => sp,
        }
    }

    /// The step of an `await` once its operand settled: the code after it runs one microtask
    /// later, as in Node (rt_abi_async.md §1, std's sched_micro.velt). Only when the task's
    /// await word (`*(*cx)`) is not 0 can another job run first; then `schedAwaitTick` queues the
    /// step and its ticket is waited for. `drop_held` drops the settled value when the state is
    /// cancelled meanwhile. Standard-library code takes no step: the prelude counts Node's steps
    /// itself (std/prelude/promise.velt). Nor does a program in which nothing can make the word
    /// non-0 (await_order.rs): it is lowered again without any step code. Nor does an object
    /// literal's slot method, which JS doesn't have (`AsyncCx::forwarder`).
    /// Returns whether step code was emitted.
    pub(super) fn await_step(
        &mut self,
        drop_held: impl for<'a, 'b, 'c> Fn(&'c mut FnLower<'a, 'b>) + 'static,
    ) -> bool {
        if !self.takes_steps() {
            return false;
        }
        self.step(None, drop_held)
    }

    /// The first step of an inline `Promise.all` that settled: its reaction, `mark` what
    /// `all_mark` kept of the inputs that settled before the last.
    pub(super) fn reaction_step(
        &mut self,
        mark: Option<vir::Local>,
        drop_held: impl for<'a, 'b, 'c> Fn(&'c mut FnLower<'a, 'b>) + 'static,
    ) -> bool {
        if !self.takes_steps() {
            return false;
        }
        self.step(mark, drop_held)
    }

    /// Does an `await` here take a step (see [`await_step`](Self::await_step))?
    pub(super) fn takes_steps(&self) -> bool {
        !self.in_std() && !self.asyncx.as_ref().is_some_and(|a| a.forwarder)
    }

    /// Is the task's await word (`*(*cx)`) not 0: another job of the task may run first?
    pub(super) fn others_queued(&mut self, cx: &Operand) -> Operand {
        let cxp = self.operand_place(cx.clone(), Ty::Ptr);
        let wp = self.copy_to_temp(Operand::Copy(proj(&cxp, Proj::Deref(Ty::Ptr))), Ty::Ptr);
        let wpp = self.operand_place(Operand::Copy(Place::local(wp)), Ty::Ptr);
        let w = self.copy_to_temp(Operand::Copy(proj(&wpp, Proj::Deref(Ty::U32))), Ty::U32);
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, Operand::Copy(Place::local(w)), cint(0, Ty::U32)),
        )
    }

    /// The step itself ([`await_step`](Self::await_step)), in std code too: async generators
    /// take Node's steps in every caller (generator.rs).
    pub(super) fn step(
        &mut self,
        mark: Option<vir::Local>,
        drop_held: impl for<'a, 'b, 'c> Fn(&'c mut FnLower<'a, 'b>) + 'static,
    ) -> bool {
        if self.dead() || self.cx.takes_no_steps() || self.entry_no_steps {
            return false;
        }
        let cx = self.poll_cx();
        let busy = self.others_queued(&cx);
        let (slow, done) = (self.new_block(), self.new_block());
        self.branch(busy, slow, done);
        self.switch_to(slow);
        let t = self.temp(Ty::U64);
        match mark {
            Some(m) => {
                let args = vec![cx, Operand::Copy(Place::local(m)), Self::cbool(true)];
                self.sched_job(Job::AllTick, args, Some(Place::local(t)));
            }
            None => self.sched_job(Job::AwaitTick, vec![cx], Some(Place::local(t))),
        }
        let queued = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, Operand::Copy(Place::local(t)), cint(0, Ty::U64)),
        );
        let wait = self.new_block();
        self.branch(queued, wait, done);
        self.switch_to(wait);
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let r = self.temp(Ty::U32);
        let cx = self.poll_cx();
        self.sched_job(
            Job::AwaitReady,
            vec![Operand::Copy(Place::local(t)), cx],
            Some(Place::local(r)),
        );
        self.after_poll(k, Operand::Copy(Place::local(r)), drop_held);
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// `check_result` of what an `await` gives.
    pub(super) fn check_awaited(&mut self, res: vir::Local, ret: TyId, err: TyId) -> Operand {
        self.awaited_error = true;
        let v = self.check_result(res, ret, err);
        self.awaited_error = false;
        v
    }

    /// [`check_awaited`](Self::check_awaited), or where `calm` says that the promise fulfills
    /// ([`calm_call`](Self::calm_call)), its value.
    fn awaited_result(&mut self, res: vir::Local, ret: TyId, err: TyId, calm: bool) -> Operand {
        match calm && !self.cx.is_never(ret) {
            true => self.ok_result(res, ret, err),
            false => self.check_awaited(res, ret, err),
        }
    }

    /// Move the result out of a finished state (at `ptr + 0`); a `Result` from a throwing
    /// child is checked like a call result (error → handler or propagate).
    fn take_result(
        &mut self,
        ptr: Operand,
        ret: TyId,
        throws: Option<TyId>,
        calm: bool,
    ) -> Operand {
        let base = self.operand_place(ptr, Ty::Ptr);
        match throws {
            Some(e) => {
                let rty = self.cx.intern(TyKind::Result(ret, e));
                let rv = self.cx.ty(rty);
                let t = self.copy_to_temp(Operand::Copy(proj(&base, Proj::Deref(rv))), rv);
                self.awaited_result(t, ret, e, calm)
            }
            None => match self.cx.ty(ret) {
                Ty::Unit => unit(),
                vt => self.own_value(Operand::Copy(proj(&base, Proj::Deref(vt))), ret),
            },
        }
    }

    /// `await yieldNow()`: let other ready tasks run, resume on the next poll. Under the
    /// executor in Velt the resume asks first whether this is a later poll than the one it
    /// yielded in (`schedYieldReady`): the same poll may poll it again for the task's microtasks
    /// (#3241), and it stays suspended then.
    fn await_yield(&mut self) -> Operand {
        let cx = self.poll_cx();
        // The yield's token (its record on its task's list, or none: sched_yield.velt, #3687),
        // kept across the suspension: the resume asks by it whose turn came (the children of an
        // inline `Promise.all` share their parent's cx, and a resume may poll with another cx
        // than the yield's), and the cancel drops it.
        let t = self.sched_yield(cx);
        let token = Some(self.copy_to_temp(t, Ty::U64));
        let (k, resume) = self.suspension();
        self.tla_suspends();
        // The suspension itself, a block of its own: a resume asked too early comes back to it.
        let suspend = self.new_block();
        self.goto(suspend);
        self.switch_to(suspend);
        self.set_tag(k);
        self.terminate(Terminator::Return(cint(0, Ty::U32)));
        let drop_yield: Awaited = Rc::new(move |lw| {
            if let Some(token) = token {
                lw.sched_yield_drop(Operand::Copy(Place::local(token)));
            }
        });
        self.cancel_block(k, drop_yield);
        self.switch_to(resume);
        if let Some(token) = token {
            let cx = self.poll_cx();
            let ready = self.sched_yield_ready(cx, Operand::Copy(Place::local(token)));
            let go = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, ready, cint(0, Ty::U32)));
            let (go_bb, wait_bb) = (self.new_block(), self.new_block());
            self.branch(go, go_bb, wait_bb);
            self.switch_to(wait_bb);
            // Still suspended at `k`: the next poll asks again. Back through the suspension,
            // since in a program that catches panics the resume marked the state as polled
            // (`POLLING`, which no poll resumes), and the yield would never be asked again
            // (#3596).
            self.goto(suspend);
            self.switch_to(go_bb);
        }
        unit()
    }

    /// Evaluate a promise-typed expression to an owned `VeltFut*`. A promise read from a
    /// place without moving it is taken out (the place becomes null, which drops as nothing).
    /// A call is not started (start.rs): the awaiter or the new task runs it from the start.
    pub(super) fn take_promise(&mut self, e: &hir::Expr) -> Operand {
        use hir::ExprKind as K;
        let moved = matches!(
            e.kind,
            K::Local(_, UseMode::Move)
                | K::Field {
                    mode: UseMode::Move,
                    ..
                }
                | K::UnwrapSome(_, UseMode::Move)
                | K::UnwrapVariant {
                    mode: UseMode::Move,
                    ..
                }
        );
        if moved {
            return self.consume(e);
        }
        self.lazy_call = matches!(e.kind, K::Call { .. });
        let v = self.expr(e);
        self.lazy_call = false;
        match v {
            Operand::Copy(p) if !self.take_temp(&p) => {
                let t = self.copy_to_temp(Operand::Copy(p.clone()), Ty::Ptr);
                self.assign(p, Rvalue::Use(cint(0, Ty::Ptr)));
                Operand::Copy(Place::local(t))
            }
            v => v,
        }
    }

    /// `await` of a heap future `fut` (owned) of promise type `pty`: its result moves out of
    /// the slot (`+16`) before the future is freed; a rejection is rethrown. (An async extern's
    /// foreign slot was adopted by its wrapper already, async_fn/foreign_promise.rs.)
    pub(in crate::lower) fn await_heap(&mut self, fut: Operand, pty: TyId) -> Operand {
        self.await_heap_of(fut, pty, false)
    }

    /// `calm`: it is known to fulfill ([`calm_call`](Self::calm_call)).
    fn await_heap_of(&mut self, fut: Operand, pty: TyId, calm: bool) -> Operand {
        let ty = self.cx.promise_result(pty);
        let err = self.cx.promise_error(pty);
        let slot_ty = self.cx.promise_slot(pty);
        let res = self.poll_heap(fut, slot_ty);
        match (res, err) {
            (Some(r), Some(e)) => self.awaited_result(r, ty, e, calm),
            (Some(r), None) => self.owned_result(Some(r), ty),
            (None, _) => unit(),
        }
    }

    /// Polls the heap future `fut` (owned) until it settled: what its slot of type `slot_ty` held,
    /// the future freed.
    fn poll_heap(&mut self, fut: Operand, slot_ty: TyId) -> Option<vir::Local> {
        let f = self.copy_to_temp(fut, Ty::Ptr);
        let fp = Operand::Copy(Place::local(f));
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let r = self.temp(Ty::U32);
        let cx = self.poll_cx();
        let drop_arg = fp.clone();
        let drop_child: Awaited = Rc::new(move |lw| lw.fut_drop_call(vec![drop_arg.clone()]));
        self.awaiting(drop_child.clone(), |lw| {
            lw.fut_poll_call(vec![fp.clone(), cx], Place::local(r));
        });
        self.after_poll(k, Operand::Copy(Place::local(r)), move |lw| drop_child(lw));
        let vt = self.cx.ty(slot_ty);
        let res = (vt != Ty::Unit).then(|| {
            let slot = self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, fp.clone(), cint(16, Ty::U64)),
            );
            let sp = self.operand_place(slot, Ty::Ptr);
            self.copy_to_temp(Operand::Copy(proj(&sp, Proj::Deref(vt))), vt)
        });
        self.fut_drop_call(vec![fp]);
        // The promise settled: one step before the code after the `await` runs, as in Node.
        self.await_step(move |lw| {
            if let Some(r) = res {
                lw.drop_glue(Place::local(r), slot_ty);
            }
        });
        res
    }
}

/// The fully qualified name of the prelude's top-level `await` mark (std/prelude/process.velt).
const TLA_MARK: &str = velt_common::std_hook!(top_level_await_at);

impl super::super::Cx<'_> {
    /// Can nothing observe an `await` step (`Cx::no_await_steps`)?
    pub(in crate::lower) fn takes_no_steps(&self) -> bool {
        record::asked("no_await_steps", || ().say(), || self.no_await_steps.say());
        self.no_await_steps
    }

    /// Can nothing observe the steps of the entry (`Cx::entry_no_steps`)?
    pub(in crate::lower) fn entry_takes_no_steps(&self) -> bool {
        record::asked("entry_no_steps", || ().say(), || self.entry_no_steps.say());
        self.entry_no_steps
    }

    /// Is function `def` one written as a value, which its name says?
    pub(in crate::lower) fn is_closure_literal(&self, def: DefId) -> bool {
        matches!(self.hir.def(def), hir::Def::Fn(f)
            if f.name.ends_with('}') && f.name.contains("{closure#"))
    }

    /// Does closure `def` at `targs` take its scalar parameters by pointer
    /// (`Cx::by_ref_params`)?
    pub(in crate::lower) fn by_ref_param(&self, def: DefId, targs: &[TyId]) -> bool {
        if !self.is_closure_literal(def) {
            return false;
        }
        let on = self.by_ref_params.contains(&(def, targs.to_vec()));
        record::asked("by_ref_param", || (def, targs).say(), || on.say());
        on
    }

    /// Where closure `def` is made (`Cx::closure_parents`).
    pub(in crate::lower) fn closure_parent(&self, def: DefId) -> Option<(Option<DefId>, bool)> {
        let parent = self.closure_parents.get(&def).copied();
        record::asked("closure_parent", || def.say(), || parent.say());
        parent
    }

    /// Was closure `def` made with a rest parameter (`Cx::rest_closures`)?
    pub(in crate::lower) fn rest_closure(&self, def: DefId) -> bool {
        if !self.is_closure_literal(def) {
            return false;
        }
        let on = self.rest_closures.contains(&def);
        record::asked("rest_closure", || def.say(), || on.say());
        on
    }

    /// The prelude's `topLevelAwaitAt`, once looked up (none when the program lacks it).
    pub(in crate::lower) fn tla_mark(&mut self) -> Option<DefId> {
        crate::lower::record::answer("tla_mark", (), |o| self.find_tla_mark(o))
    }

    fn find_tla_mark(&mut self, o: Overview<'_>) -> Option<DefId> {
        let hir = self.hir;
        *self.tla_mark.get_or_insert_with(|| {
            (0..hir.all_defs(o).len() as u32)
                .map(DefId)
                .find(|&d| matches!(hir.def(d), hir::Def::Fn(f) if f.name == TLA_MARK))
        })
    }
}
