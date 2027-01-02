//! Generators (`function*`; hir_encodings.md "Generators", docs/internals/design/iteration.md):
//! the async state machine with `yield` as a suspension.
//!
//! - The poll function of a generator instance is its *resume* function: `f$poll(state, cx)`
//!   with a null `cx` (it never awaits) returning [`GEN_DONE`], [`GEN_YIELDED`] (the value is in
//!   the result region at offset 0: the `Ok` payload of `Result<T, E>`, at the same place
//!   whatever `E` is, `gen_slot_error`) or [`GEN_THREW`] (the region holds `Err(e)`). Each `yield`
//!   stores the value, sets the tag and returns; its resume block continues after the `yield`.
//! - The *close* path (`f$drop`, `return()`, dropping the generator): the dispatch case
//!   `DROP_BIT | k` of `yield` `k` runs everything a `return;` there would run — the `finally`
//!   blocks and drops (`using` disposals) of the scopes the `yield` is in — then finishes. A
//!   generator that never started drops its arguments; a finished one does nothing.
//! - A generator *value* (`Generator<T, E>`, a prelude class) is one heap object
//!   `[table: ptr][class fields…][state…]` ([`Cx::gen_state_off`]); the table holds the instance's resume, close
//!   and free functions (`gen_object.rs`). A `for...of` over a direct call keeps the state in a
//!   frame local instead (`GeneratorEmbed`): resumed directly, closed by its drop.
//! - An *async* generator (`async function*`, hir_encodings.md "Async generators") is polled
//!   with the awaiting function's `cx`: `await`s suspend with 0 (PENDING) and the results above
//!   are shifted by one ([`FnLower::gen_code`]). `await AsyncGeneratorResume(g)` is a suspension
//!   of the consumer that polls `g`. Its awaited close (`return()`) sets `CLOSE_BIT` (`f$close`,
//!   [`Work::AsyncCloseStart`]) and polls: case `CLOSE_BIT | k` runs the close path, whose
//!   `finally` blocks may `await`; the dropping close (`DROP_BIT`, no `cx`) runs the same path
//!   when it does not await, else only drops ([`close_block`](FnLower::close_block)).

use velt_sema::hir::{self, DefId, FnDef, Intrinsic, PassMode, TyId, TyKind};

use super::gen_close::RETURN_THREW;
use super::{AsyncInfo, Unstarted, CLOSE_BIT, DONE, DROP_BIT};
use crate::lower::operand::proj;
use crate::lower::{cint, unit, Cx, FnLower, LkMode, ScopeKind, Work};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Resume results.
pub(super) const GEN_DONE: i128 = 0;
pub(super) const GEN_YIELDED: i128 = 1;
pub(super) const GEN_THREW: i128 = 2;
/// The close path ended at a `return` in a `finally` it ran (`AsyncCx::closing`): only a close
/// reports it ([`FnLower::gen_return`], [`FnLower::agen_close`]); the drops ignore it.
pub(super) const GEN_RETURNED: i128 = 3;
/// [`FnLower::gen_return`]'s results: closed, ended by a `return` in a `finally`, or not closed
/// because the generator is running (the caller throws "Generator is already running").
pub(super) const RETURN_CLOSED: i128 = 0;
pub(super) const RETURN_RETURNED: i128 = 1;
pub(super) const RETURN_RUNNING: i128 = 2;
/// The `cx` a sync generator is closed with by `return()`, where its drop passes null.
const EXPLICIT_CLOSE: i128 = 1;
/// Tag of a generator whose body is running: resuming or closing it from inside (`next()` or
/// `return()` through a reference it holds to itself) panics, as JS throws "Generator is already
/// running". A call keeps its receiver alive (stabilize.rs), so the body cannot drop the last
/// reference to its own generator; were it dropped anyway (`DROP_BIT | GEN_RUNNING`), freeing
/// the state under the running body would be unsound, so that panics too. `velt_opt`'s
/// `frame_slots` recognizes a generator's resume function by this dispatch case (and then
/// never marks its frame `noalias`): keep the two in step.
pub(super) const GEN_RUNNING: i128 = 0x7FFF_FFFE;
/// Byte offsets of the table entries: resume `(state, cx) -> u32`, close `(state)`, free `(obj)`,
/// and for an async generator close-start `(state)` ([`Work::AsyncCloseStart`]).
pub(super) const TABLE_RESUME: i128 = 0;
pub(super) const TABLE_CLOSE: i128 = 8;
pub(super) const TABLE_FREE: i128 = 16;
pub(super) const TABLE_CLOSE_START: i128 = 24;
/// A sync generator's return function ([`Work::GenReturn`]), after the trace slot.
pub(super) const TABLE_RETURN: i128 = 40;

/// A local holding a generator's state inline (`GeneratorEmbed`).
#[derive(Clone, Debug)]
pub(in crate::lower) struct GenLocal {
    pub def: DefId,
    pub targs: Vec<TyId>,
    pub info: AsyncInfo,
}

/// Where a generator operand's state is and how to drive it.
pub(super) enum GenRef {
    /// Inline state at `state` (a pointer): direct calls of the instance's functions.
    Inline { state: Operand, gen: GenLocal },
    /// A generator object (its state at byte `off`): through its table.
    Boxed { obj: Operand, off: i128 },
}

impl Cx<'_> {
    /// `[T, E]` of a generator's declared result (`Generator<T, E>`, `Iterator<T, E>` or
    /// `Iterable<T, E>`), substituted.
    pub(in crate::lower) fn gen_args(&mut self, f: &FnDef, targs: &[TyId]) -> (TyId, TyId) {
        let ret = self.subst(f.ret, targs);
        match self.kind(ret) {
            TyKind::Adt(_, a) | TyKind::Dyn(_, a) if a.len() >= 2 => (a[0], a[1]),
            _ => crate::lower::ice("generator result is not a generator type"),
        }
    }

    /// `N` of a generator's declared result `Generator<T, E, N>` (`never` for any other),
    /// substituted.
    pub(in crate::lower) fn gen_next_arg(&mut self, f: &FnDef, targs: &[TyId]) -> TyId {
        let ret = self.subst(f.ret, targs);
        match self.kind(ret) {
            TyKind::Adt(_, a) if a.len() == 3 => a[2],
            _ => self.intern(TyKind::Never),
        }
    }

    /// The error type a generator's result slot is laid out with: `e`, or where the body throws
    /// nothing, any other, so the value is in the same place whatever the error type
    /// (gen_error.rs).
    pub(in crate::lower) fn gen_slot_error(&mut self, e: Option<TyId>) -> TyId {
        match self.error_ty(e) {
            Some(e) => e,
            None => self.intern(TyKind::Bool),
        }
    }

    /// `[T, E]` of a `Generator<T, E, N>` value type.
    pub(in crate::lower) fn gen_value_args(&mut self, t: TyId) -> (TyId, TyId) {
        match self.kind(t) {
            TyKind::Adt(_, a) if a.len() >= 2 => (a[0], a[1]),
            _ => crate::lower::ice("generator operand is not a `Generator<T, E>`"),
        }
    }
}

impl FnLower<'_, '_> {
    /// Is `i` an operation on a generator that [`Self::generator_intrinsic`] lowers?
    pub(in crate::lower) fn steps_generator(i: Intrinsic) -> bool {
        use Intrinsic as I;
        matches!(
            i,
            I::GeneratorResumeWith
                | I::GeneratorThrow
                | I::YieldDelegate
                | I::GeneratorValue
                | I::GeneratorReturn
                | I::GeneratorDispose
                | I::GeneratorClosing
                | I::AsyncGeneratorValue
                | I::AsyncGeneratorDispose
        )
    }

    /// The operations of [`Self::steps_generator`].
    pub(in crate::lower) fn generator_intrinsic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
    ) -> Operand {
        use Intrinsic as I;
        match (i, args) {
            (I::GeneratorResumeWith, [g, v]) => self.gen_resume_with(g, v),
            (I::GeneratorThrow, [g, e]) => self.gen_throw(g, e),
            (I::YieldDelegate, [g]) => self.yield_delegate(g),
            (I::GeneratorValue | I::AsyncGeneratorValue, [g]) => self.gen_value(g),
            (I::GeneratorReturn, [g]) => self.gen_return(g, true),
            (I::GeneratorDispose, [g]) => self.gen_return(g, false),
            (I::GeneratorClosing, []) => self.gen_closing(),
            (I::GeneratorClosing, [_]) => self.gen_stopped(),
            (I::AsyncGeneratorDispose, [g]) => self.gen_dispose(g),
            _ => crate::lower::ice("a generator operation with other operands"),
        }
    }

    /// Is the function being lowered a generator's resume function (or an async generator's
    /// poll function)?
    pub(in crate::lower) fn in_generator(&self) -> bool {
        self.asyncx.as_ref().is_some_and(|a| a.generator)
    }

    /// Result code `c` (a `GEN_*` code) of the generator being lowered: one more in an async
    /// generator, whose 0 is PENDING (it awaits).
    pub(super) fn gen_code(&mut self, c: i128) -> i128 {
        c + i128::from(self.actx().async_gen)
    }

    /// The dispatch case of a finished async generator: DONE again (`next()` after the end).
    pub(super) fn done_case(&mut self) {
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        let done = self.gen_code(GEN_DONE);
        self.terminate(Terminator::Return(cint(done, Ty::U32)));
        self.actx().cases.push((DONE, b));
    }

    /// `yield v` (`Intrinsic::Yield`) in a generator body (module docs): its value once
    /// resumed (type `ty`; `dflt` when `next()` passed none, gen_send.rs).
    pub(in crate::lower) fn yield_value(
        &mut self,
        v: &hir::Expr,
        dflt: Option<&hir::Expr>,
        ty: TyId,
    ) -> Operand {
        let value = self.consume(v);
        if self.dead() {
            return unit();
        }
        if self.actx().async_gen {
            // `yield v` awaits `v` first in Node: one step before the request settles.
            let ty = self.sub(v.ty);
            let held = match &value {
                Operand::Copy(p) => Some(p.clone()),
                _ => None,
            };
            self.await_step(move |lw| {
                if let Some(p) = &held {
                    lw.drop_glue(p.clone(), ty);
                }
            });
        }
        if !matches!(value, Operand::Const(vir::Const::Unit, _)) {
            let p = self.out_place();
            self.store(p, value);
        }
        let (k, resume) = self.suspension();
        self.set_tag(k);
        let yielded = self.gen_code(GEN_YIELDED);
        self.terminate(Terminator::Return(cint(yielded, Ty::U32)));
        self.close_block(k);
        self.throw_block(k);
        self.trace_block(k);
        self.switch_to(resume);
        self.set_tag(GEN_RUNNING);
        self.received(dflt, ty)
    }

    /// On the unwind out of a state machine's body (cleanup.rs `machine_resume_block`), after
    /// the pad dropped what its state held: it is finished, not running. Closing or dropping it
    /// then does nothing instead of dropping those values again (a generator: instead of
    /// panicking, which during the cleanup of the frame holding it would abort), and a
    /// generator's `next()` reports done.
    pub(in crate::lower) fn mark_unwound(&mut self) {
        self.end_state();
    }

    /// The dispatch cases of a running generator, resumed (`GEN_RUNNING`, also `CLOSE_BIT |
    /// GEN_RUNNING`) or closed (`DROP_BIT | GEN_RUNNING`): see [`GEN_RUNNING`].
    pub(super) fn running_case(&mut self) {
        let saved = self.cur;
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        self.switch_to(b);
        self.panic_msg("generator is already running");
        self.switch_to(saved);
        let cases = &mut self.actx().cases;
        cases.push((GEN_RUNNING, b));
        cases.push((DROP_BIT | GEN_RUNNING, b));
    }

    /// The close path of `yield` `k`: what `return;` at the `yield` runs (module docs). In an
    /// async generator it is the `CLOSE_BIT` case (awaited); the `DROP_BIT` case (dropped,
    /// nothing awaits it) is the same unless that cleanup awaits, when it only drops.
    pub(super) fn close_block(&mut self, k: i128) {
        let saved = self.cur;
        let d = self.new_block();
        self.live[d.0 as usize] = true;
        self.switch_to(d);
        self.set_tag(GEN_RUNNING);
        let before = self.actx().next_tag;
        self.actx().closing = true;
        // An async generator's cleanup may await, which a shared one would hide from here.
        if self.actx().async_gen || !self.close_exit() {
            self.emit_drops_from(0);
            if !self.dead() {
                self.finish_close();
            }
        }
        self.actx().closing = false;
        let awaits = self.actx().next_tag != before;
        self.switch_to(saved);
        if !self.actx().async_gen {
            return self.actx().cases.push((DROP_BIT | k, d));
        }
        self.actx().cases.push((CLOSE_BIT | k, d));
        if !awaits {
            return self.actx().cases.push((DROP_BIT | k, d));
        }
        let c = self.new_block();
        self.live[c.0 as usize] = true;
        self.switch_to(c);
        self.cancel_exit();
        self.switch_to(saved);
        self.actx().cases.push((DROP_BIT | k, c));
    }

    /// The generator operand `g` (a `Generator<T, E>` place).
    pub(super) fn gen_ref(&mut self, g: &hir::Expr) -> GenRef {
        if let hir::ExprKind::Local(l, _) = &g.kind {
            if let Some(gen) = self.info[l.0 as usize].gen.clone() {
                let p = self.local_place(*l);
                let state = self.addr(p);
                return GenRef::Inline { state, gen };
            }
        }
        let gty = self.sub(g.ty);
        let off = self.cx.gen_state_off(gty);
        let v = self.expr(g);
        let obj = self.copy_to_temp(v, Ty::Ptr);
        GenRef::Boxed {
            obj: Operand::Copy(Place::local(obj)),
            off,
        }
    }

    /// Pointer to the state of `g`.
    pub(super) fn gen_state(&mut self, g: &GenRef) -> Operand {
        match g {
            GenRef::Inline { state, .. } => state.clone(),
            GenRef::Boxed { obj, off } => self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, obj.clone(), cint(*off, Ty::U64)),
            ),
        }
    }

    /// Entry `off` of the table of generator object `obj`.
    pub(in crate::lower) fn gen_table_entry(&mut self, obj: Operand, off: i128) -> Operand {
        let op = self.operand_place(obj, Ty::Ptr);
        let table = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&op, Proj::Deref(Ty::Ptr)))),
        );
        let at = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, table, cint(off, Ty::U64)),
        );
        let ap = self.operand_place(at, Ty::Ptr);
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&ap, Proj::Deref(Ty::Ptr)))),
        )
    }

    /// Run `g` to its next `yield` or its end (an async generator: or until it awaits, with the
    /// poll context `cx`): the resume result (`u32`).
    pub(super) fn gen_step(&mut self, g: &GenRef, cx: Operand) -> Operand {
        let state = self.gen_state(g);
        match g {
            GenRef::Inline { gen, .. } => {
                let r = self.temp(Ty::U32);
                let callee = vir::Callee::Func(gen.info.poll);
                self.call(callee, vec![state, cx], Some(Place::local(r)), false);
                Operand::Copy(Place::local(r))
            }
            GenRef::Boxed { obj, .. } => {
                let f = self.gen_table_entry(obj.clone(), TABLE_RESUME);
                self.call_entry(f, vec![state, cx], vec![Ty::Ptr, Ty::Ptr], Ty::U32)
            }
        }
    }

    /// `GeneratorResume(g)`: true when a value was yielded; an error thrown by the body is
    /// rethrown here (to the enclosing handler, or out of this function).
    pub(in crate::lower) fn gen_resume(&mut self, g: &hir::Expr) -> Operand {
        let (caller, gr) = (self.steps_as_caller(g), self.gen_ref(g));
        let r = self.step_as_caller(caller, |lw| lw.gen_step(&gr, cint(0, Ty::Ptr)));
        self.gen_result(g, &gr, r, 0)
    }

    /// `await AsyncGeneratorResume(g)`: poll `g` with this function's context, suspending
    /// while it awaits; then like [`gen_resume`](Self::gen_resume).
    pub(in crate::lower) fn agen_resume(&mut self, g: &hir::Expr) -> Operand {
        if self.dead() {
            return unit();
        }
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let gr = self.gen_ref(g);
        let cx = self.poll_cx();
        let r = self.gen_step(&gr, cx);
        let r = Operand::Copy(Place::local(self.copy_to_temp(r, Ty::U32)));
        self.after_poll(k, r.clone(), |_| {});
        self.gen_result(g, &gr, r, 1)
    }

    /// `await AsyncGeneratorReturn(g)`: request the close (`CLOSE_BIT`, a no-op once done),
    /// then poll `g` until its cleanup finished. With `flag` (the call's type is
    /// `Promise<bool>`, std's `[GENERATOR_RETURN_VALUE]`), true when a `return` in a `finally`
    /// ended the close. What a `finally` or a disposal threw is thrown here.
    pub(in crate::lower) fn agen_close(&mut self, g: &hir::Expr, flag: bool) -> Operand {
        if self.dead() {
            return unit();
        }
        // Node awaits the return value first (AsyncGeneratorUnwrapYieldResumption, or
        // AsyncGeneratorAwaitReturn when the body is not at a `yield`): one step before the
        // close, in `return()` (std code) too.
        self.step(None, |_| {});
        let gr = self.gen_ref(g);
        let state = self.gen_state(&gr);
        match &gr {
            GenRef::Inline { gen, .. } => {
                let f = self
                    .cx
                    .func(Work::AsyncCloseStart(gen.def, gen.targs.clone()));
                self.call(vir::Callee::Func(f), vec![state], None, false);
            }
            GenRef::Boxed { obj, .. } => {
                let f = self.gen_table_entry(obj.clone(), TABLE_CLOSE_START);
                self.call_entry(f, vec![state], vec![Ty::Ptr], Ty::Unit);
            }
        }
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let gr = self.gen_ref(g);
        let cx = self.poll_cx();
        let r = self.gen_step(&gr, cx);
        let r = Operand::Copy(Place::local(self.copy_to_temp(r, Ty::U32)));
        self.after_poll(k, r.clone(), |_| {});
        let gty = self.sub(g.ty);
        let te = self.cx.gen_value_args(gty);
        // With an error type of its own for each function, std's `return()` has none.
        let nowhere =
            self.cx.hir.types().one_error.is_none() && self.throws.is_none() && !self.in_try();
        if nowhere {
            self.push_scope(ScopeKind::Uncaught);
        }
        if self.steps_throw(g) {
            self.raise_close_error(&gr, &r, cint(GEN_THREW + 1, Ty::U32), te);
        }
        if nowhere {
            self.scopes.pop();
        }
        if self.dead() || !flag {
            return unit();
        }
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, r, cint(GEN_RETURNED + 1, Ty::U32)),
        )
    }

    /// May a step of `g`, or its close, throw? Of one a `let` has just made what its function's do, of
    /// any other what those of its type do: can_throw/scan.rs `generator` counts the same.
    fn steps_throw(&mut self, g: &hir::Expr) -> bool {
        let gty = self.sub(g.ty);
        if self.cx.hir.types().one_error.is_none() && self.cx.generator_obj_kind(gty) == Some(true)
        {
            return true;
        }
        let made = match g.kind {
            hir::ExprKind::Local(l, _) => self.made_here.get(&l).cloned(),
            _ => None,
        };
        match made {
            Some((d, targs)) => self.cx.steps_throw(d, &targs),
            None => self.cx.value_throws(gty),
        }
    }

    /// The outcome of a resume of `g` that returned `r` (`shift`: 1 for an async generator's
    /// codes): true when a value was yielded; a thrown error is rethrown here.
    pub(super) fn gen_result(
        &mut self,
        g: &hir::Expr,
        gr: &GenRef,
        r: Operand,
        shift: i128,
    ) -> Operand {
        let gty = self.sub(g.ty);
        let (t, e) = self.cx.gen_value_args(gty);
        let yielded = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, r.clone(), cint(GEN_YIELDED + shift, Ty::U32)),
        );
        let e = self.cx.error_ty(Some(e));
        if let Some(e) = e.filter(|_| self.steps_throw(g)) {
            let threw = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, r, cint(GEN_THREW + shift, Ty::U32)),
            );
            let (err_bb, ok_bb) = (self.new_block(), self.new_block());
            self.branch(threw, err_bb, ok_bb);
            self.switch_to(err_bb);
            let err = self.gen_thrown(gr, (t, e));
            self.route_error(err, e);
            self.switch_to(ok_bb);
        }
        yielded
    }

    /// The error the generator `gr`, a `Generator<t, e>`, threw, moved out of its state.
    pub(super) fn gen_thrown(&mut self, gr: &GenRef, (t, e): (TyId, TyId)) -> Operand {
        if let Some(err) = self.gen_error_as_any(gr, e) {
            return err;
        }
        let state = self.gen_state(gr);
        let at = self.gen_error_slot(state, (t, e));
        let et = self.cx.ty(e);
        Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(at), et)))
    }

    /// `GeneratorValue(g)`: the value of the last `yield`, moved out of the result region.
    pub(in crate::lower) fn gen_value(&mut self, g: &hir::Expr) -> Operand {
        let gty = self.sub(g.ty);
        let (t, e) = self.cx.gen_value_args(gty);
        let gr = self.gen_ref(g);
        let state = self.gen_state(&gr);
        let sp = self.operand_place(state, Ty::Ptr);
        if self.cx.ty(t) == Ty::Unit {
            return unit();
        }
        let e = self.cx.gen_slot_error(Some(e));
        let rty = self.cx.intern(TyKind::Result(t, e));
        let rv = self.cx.ty(rty);
        let ov = self.cx.view(rty, 0);
        let slot = proj(
            &proj(&proj(&sp, Proj::Deref(rv)), Proj::Cast(ov)),
            Proj::Field(1),
        );
        self.own_value(Operand::Copy(slot), t)
    }

    /// `GeneratorReturn(g)`: close `g` (module docs) through its return function
    /// ([`Work::GenReturn`]): [`RETURN_CLOSED`], [`RETURN_RETURNED`] (a `return` in a `finally`
    /// ended the close), or [`RETURN_RUNNING`] without closing a generator whose body is running
    /// (its own `return()` through a reference it holds), where its drop would panic.
    /// `GeneratorDispose(g)`, its drop, is the same but for `explicit`, which `GeneratorClosing()`
    /// tells.
    pub(in crate::lower) fn gen_return(&mut self, g: &hir::Expr, explicit: bool) -> Operand {
        let how = match explicit {
            true => cint(EXPLICIT_CLOSE, Ty::Ptr),
            false => cint(0, Ty::Ptr),
        };
        // The loop of a `yield*`, which closes `g` itself before the drop of its local.
        if let hir::ExprKind::Local(l, _) = &g.kind {
            self.info[l.0 as usize].gen_object = None;
        }
        let gr = self.gen_ref(g);
        let state = self.gen_state(&gr);
        let r = match &gr {
            GenRef::Inline { gen, .. } => {
                let f = self.cx.func(Work::GenReturn(gen.def, gen.targs.clone()));
                let r = self.temp(Ty::U32);
                let callee = vir::Callee::Func(f);
                self.call(callee, vec![state, how], Some(Place::local(r)), false);
                Operand::Copy(Place::local(r))
            }
            GenRef::Boxed { obj, .. } => {
                let f = self.gen_table_entry(obj.clone(), TABLE_RETURN);
                self.call_entry(f, vec![state, how], vec![Ty::Ptr; 2], Ty::U32)
            }
        };
        let r = Operand::Copy(Place::local(self.copy_to_temp(r, Ty::U32)));
        let gty = self.sub(g.ty);
        if self.steps_throw(g) {
            let te = self.cx.gen_value_args(gty);
            let threw = cint(RETURN_THREW, Ty::U32);
            match explicit {
                true => self.raise_close_error(&gr, &r, threw, te),
                // The drop: uncaught, as what the `[Symbol.dispose]()` of a dropped object throws.
                false => {
                    self.push_scope(ScopeKind::Uncaught);
                    self.trap_error_reported(|lw| lw.raise_close_error(&gr, &r, threw, te));
                    self.scopes.pop();
                }
            }
        }
        r
    }

    /// `GeneratorClosing()`: on the close path of the generator being lowered, does an explicit
    /// close run it? A sync generator's is run by its return function and by its drop, told apart
    /// by the `cx` they poll with ([`EXPLICIT_CLOSE`]); an async one's cleanup that awaits runs
    /// for an awaited close only, and any other is run by both. In the body's
    /// first `if`: does one close it before it started
    /// ([`close_unstarted`](Self::close_unstarted))?
    pub(in crate::lower) fn gen_closing(&mut self) -> Operand {
        let no = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        if !self.in_generator() {
            return no;
        }
        if !self.actx().closing {
            // The body's first `if`: the first one lowered.
            let first = self.actx().unstarted.as_mut();
            let asked = first.map(|u| (u.flag, std::mem::replace(&mut u.asked, true)));
            return match asked {
                Some((flag, false)) => Operand::Copy(Place::local(flag)),
                _ => no,
            };
        }
        if self.actx().async_gen {
            return FnLower::ctrue();
        }
        let cx = self.poll_cx();
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, cx, cint(0, Ty::Ptr)))
    }

    /// `GeneratorClosing(true)`: does the drop of the generator being lowered run this, and no
    /// explicit close, which hands on what it throws? The drop polls without a `cx`.
    fn gen_stopped(&mut self) -> Operand {
        if !self.in_generator() || !self.actx().closing {
            return Operand::Const(vir::Const::Bool(false), Ty::Bool);
        }
        let cx = self.poll_cx();
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, cx, cint(0, Ty::Ptr)))
    }

    /// Does the body of generator `f` start with `if (generatorClosing())`, which an explicit close
    /// before its first `next()` runs?
    pub(super) fn closes_unstarted(f: &FnDef) -> bool {
        let first = f.body.block.stmts.first();
        f.is_generator
            && first.is_some_and(|s| match &s.kind {
                hir::StmtKind::If { cond, .. } => matches!(
                    cond.kind,
                    hir::ExprKind::Call {
                        callee: hir::Callee::Intrinsic(Intrinsic::GeneratorClosing),
                        ..
                    }
                ),
                _ => false,
            })
    }

    /// The case of an explicit close of a generator that has not started, whose body begins with
    /// `if (generatorClosing())`: the body is run from its start, the flag set. `dropped`: the
    /// block that only drops the inputs, for its drop.
    pub(super) fn close_unstarted(&mut self, dropped: vir::BlockId) {
        let Some(Unstarted { flag, start, .. }) = self.actx().unstarted else {
            return;
        };
        let saved = self.cur;
        let close = self.live_block();
        self.switch_to(close);
        let yes = Operand::Const(vir::Const::Bool(true), Ty::Bool);
        self.assign(Place::local(flag), Rvalue::Use(yes));
        self.goto(start);
        let (bit, case) = match self.actx().async_gen {
            true => (CLOSE_BIT, close),
            // Its return function and its drop set the same bit: told apart by `cx`.
            false => {
                let either = self.live_block();
                self.switch_to(either);
                let cx = Operand::Copy(Place::local(self.actx().cx));
                let explicit = Rvalue::Binary(BinOp::Ne, cx, cint(0, Ty::Ptr));
                let explicit = self.rvalue_temp(Ty::Bool, explicit);
                self.branch(explicit, close, dropped);
                (DROP_BIT, either)
            }
        };
        for c in &mut self.actx().cases {
            if c.0 == bit {
                c.1 = case;
            }
        }
        self.switch_to(saved);
    }

    fn live_block(&mut self) -> vir::BlockId {
        let b = self.new_block();
        self.live[b.0 as usize] = true;
        b
    }

    /// `AsyncGeneratorDispose(g)`: close `g` without awaiting, as its drop does (module docs).
    pub(in crate::lower) fn gen_dispose(&mut self, g: &hir::Expr) -> Operand {
        let gr = self.gen_ref(g);
        let state = self.gen_state(&gr);
        match &gr {
            GenRef::Inline { gen, .. } => {
                let f = self.cx.func(Work::AsyncDrop(gen.def, gen.targs.clone()));
                self.call(vir::Callee::Func(f), vec![state], None, false);
            }
            GenRef::Boxed { obj, .. } => {
                let f = self.gen_table_entry(obj.clone(), TABLE_CLOSE);
                self.call_entry(f, vec![state], vec![Ty::Ptr], Ty::Unit);
            }
        }
        unit()
    }

    /// `let <generator> = GeneratorEmbed(gen(args))`: build the state in the local itself.
    /// Returns false when the instance's layout is not available (a generator iterating a
    /// direct call of itself), or where it is made anew in a loop that `velt dev` takes edits of
    /// ([`Self::makes_anew`]): the local then holds a generator object as usual.
    pub(in crate::lower) fn let_generator(
        &mut self,
        local: hir::LocalId,
        init: &hir::Expr,
    ) -> bool {
        let Some((def, targs, args)) = call_in(init) else {
            return false;
        };
        let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
        self.made_here.insert(local, (def, targs.clone()));
        let info = match self.makes_anew(def) {
            true => None,
            false => self.cx.async_info(def, &targs),
        };
        let Some(info) = info else {
            self.info[local.0 as usize].gen_object = Some(def);
            return false;
        };
        if self.dead() {
            return true;
        }
        self.note_generator(def, self.mode == LkMode::Plain);
        let f = self.cx.fn_def(def);
        let modes: Vec<PassMode> = f.params.iter().map(|p| p.mode).collect();
        self.push_scope(crate::lower::ScopeKind::Temps);
        let vals = self.async_args(args, &modes);
        let st = self.new_local(Ty::Agg(info.state), Some(f.name.clone()));
        self.init_state(def, &info, &Place::local(st), vals, false);
        self.pop_scope();
        let i = &mut self.info[local.0 as usize];
        i.vir = Some(st);
        i.indirect = false;
        i.gen = Some(GenLocal { def, targs, info });
        true
    }

    /// Drop of an inline generator state at `place`: close it, as [`gen_exit`](Self::gen_exit)
    /// says where the program has a `yield*` that tells how (`Program::closes_delegates`).
    pub(in crate::lower) fn drop_gen_local(&mut self, place: Place, gen: &GenLocal) {
        if let Some(how) = self.gen_exit(gen.def) {
            let f = self.cx.func(Work::GenReturn(gen.def, gen.targs.clone()));
            let a = self.addr(place);
            let r = self.temp(Ty::U32);
            let callee = vir::Callee::Func(f);
            self.call(callee, vec![a, how], Some(Place::local(r)), false);
            return;
        }
        let f = self.cx.func(Work::AsyncDrop(gen.def, gen.targs.clone()));
        let a = self.addr(place);
        // Its `finally` blocks are code of the program, and the frame may be one a drop drops.
        self.held_from_collecting(|lw| lw.call(vir::Callee::Func(f), vec![a], None, false));
    }

    /// Where a loop over a direct call of the sync generator `def` is left, what its generator is
    /// closed with: an explicit close, as JavaScript's `return()`; on the close path of the
    /// generator the loop is in, what that one is closed with. `None`: its drop closes it, in a
    /// program where nothing tells the two apart, or where an async function is cancelled.
    pub(in crate::lower) fn gen_exit(&mut self, def: DefId) -> Option<Operand> {
        if !self.cx.hir.closes_delegates() || self.cancelling || self.cx.fn_def(def).is_async {
            return None;
        }
        if self.in_generator() && self.actx().closing && !self.actx().async_gen {
            return Some(self.poll_cx());
        }
        Some(cint(EXPLICIT_CLOSE, Ty::Ptr))
    }

    /// Before the drop of the object at `place` (of type `ty`) that a local holds in place of an
    /// inline state (a generator that loops over a call of itself): close it as
    /// [`drop_gen_local`](Self::drop_gen_local) does.
    pub(in crate::lower) fn close_gen_object(&mut self, place: &Place, ty: TyId, def: DefId) {
        let Some(how) = self.gen_exit(def) else {
            return;
        };
        let off = self.cx.gen_state_off(ty);
        let obj = Operand::Copy(place.clone());
        let obj = Operand::Copy(Place::local(self.copy_to_temp(obj, Ty::Ptr)));
        let gr = GenRef::Boxed {
            obj: obj.clone(),
            off,
        };
        let state = self.gen_state(&gr);
        let f = self.gen_table_entry(obj, TABLE_RETURN);
        self.call_entry(f, vec![state, how], vec![Ty::Ptr; 2], Ty::U32);
    }

    /// `GeneratorEmbed(call)` outside a `let` it can embed into: the call's generator object.
    pub(in crate::lower) fn gen_embed_value(&mut self, init: &hir::Expr) -> Operand {
        let Some((def, targs, args)) = call_in(init) else {
            crate::lower::ice("GeneratorEmbed of something other than a generator call")
        };
        let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
        self.gen_new_call(def, targs, args)
    }
}

/// The generator call inside `GeneratorEmbed(call)`.
fn call_in(init: &hir::Expr) -> Option<(DefId, &[TyId], &[hir::Expr])> {
    let call = match &init.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::GeneratorEmbed),
            args,
        } => args.first()?,
        _ => init,
    };
    match &call.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Def(d, targs),
            args,
        } => Some((*d, targs.as_slice(), args.as_slice())),
        _ => None,
    }
}

/// The generator function, with its type arguments, whose call a `let` of `init` builds the generator
/// of in the variable itself.
pub(in crate::lower) fn embedded_call(init: &hir::Expr) -> Option<(DefId, &[TyId])> {
    let embed = matches!(
        &init.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::GeneratorEmbed),
            ..
        }
    );
    call_in(init)
        .filter(|_| embed)
        .map(|(d, targs, _)| (d, targs))
}
