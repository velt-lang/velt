//! Async functions as state machines (docs/internals/contracts/rt_abi_async.md §1).
//!
//! An async function instance `f` becomes:
//! - `f$poll(state: ptr, cx: ptr) -> u32` ([`Work::Poll`]): the body lowered once, like a sync
//!   function, with its result written at `state + 0` and every `await` split into
//!   "poll the child; if pending, remember where we are and return 0" plus a *resume block*.
//!   The entry block switches on the state's tag: `0` starts the body, `k` resumes after
//!   suspension `k`, `DROP_BIT | k` runs the *cancel block* of suspension `k` (drops the pending
//!   child and every live value, without running `finally` code), anything else returns 0.
//! - `f$drop(state: ptr)` ([`Work::AsyncDrop`]): sets `DROP_BIT` in the tag and calls the poll
//!   function, so cancellation reuses the scope/drop-flag machinery of the body.
//! - `f` itself ([`Work::Fn`]) with the ordinary calling convention: builds the initial state
//!   from its arguments and boxes it with the executor's `schedBox` (a promise *value*).
//!
//! The state struct is not designed up front: after the poll function is built, spill.rs runs a
//! liveness analysis on it and moves every VIR local that is live at function entry (i.e. live
//! across some suspension: params, drop flags, locals, temporaries, embedded child states)
//! into the state; everything else stays a VIR local. Its layout is `[result @0] tag: u32,
//! spilled…`; field 0 is the tag, and the result region is addressed directly at offset 0.
//!
//! `await` of a direct call to a compiled async function embeds the child's state in the
//! parent's (no allocation); other awaits poll heap futures (suspend.rs). Task/promise
//! intrinsics are in tasks.rs, shared-state intrinsics in sync.rs.

mod all;
mod all_child;
pub(in crate::lower) mod all_early;
mod all_frame;
mod all_order;
mod all_settle;
pub(super) mod ask;
pub(in crate::lower) use ask::Ask;
pub(crate) mod await_order;
mod awaited_value;
mod client_gone;
mod context;
mod ctor;
mod foreign_promise;
mod gen_close;
mod gen_error;
mod gen_object;
mod gen_send;
mod gen_trace;
pub(in crate::lower) use gen_trace::TABLE_TRACE;
mod generator;
mod hand;
mod kept;
mod lazy_return;
mod lazy_union;
mod lock_sets;
mod spawn;
mod spill;
mod start;
mod suspend;
mod sync;
pub(in crate::lower) use sync::BoxHold;
mod same;
mod tasks;
mod value;
mod widen;

use super::record::{self, Say as _};
use rustc_hash::FxHashMap;

pub(super) use generator::{embedded_call, GenLocal};
use velt_sema::hir::{self, DefId, FnDef, PassMode, TyId, TyKind};

use super::flags::FlagScan;
use super::{cint, Cx, FnLower, LInfo, LState, LkMode, Work};
use crate::vir::{
    self, AggId, BlockId, FuncId, Local, Operand, Place, Proj, Rvalue, Terminator, Ty,
};

/// Aggregate id used for the state struct while its layout is unknown (patched by spill.rs).
const PLACEHOLDER: AggId = AggId(u32::MAX);
/// Tag bit that turns a resume into a cancellation (set by the drop function).
const DROP_BIT: i128 = 0x8000_0000;
/// Tag bit that turns a resume of an async generator into its *awaited* close (generator.rs:
/// `return()`): at a `yield` it runs the `finally` blocks and disposals, which may `await`.
/// `DONE | CLOSE_BIT` is `DONE`.
const CLOSE_BIT: i128 = 0x4000_0000;
/// Tag bit of a generator's trace (gen_trace.rs): the case `TRACE_BIT | k` visits what the state
/// holds at suspension `k`, with `cx` pointing to the trace glue's `(visit, ctx)`.
const TRACE_BIT: i128 = 0x2000_0000;
/// Tag of a finished state machine (never resumed; dropping it is a no-op).
const DONE: i128 = 0x7FFF_FFFF;
/// Tag of an async function's state while its poll runs, in a program that catches panics
/// (cleanup.rs): no dispatch case, so polling or dropping it does nothing. A poll that unwinds
/// through a call with a cleanup pad ends `DONE`, its state's values dropped by the pad; one
/// that unwinds through a call without a pad (an extern's) leaves this tag, and the frame
/// holding the state then drops it as nothing, where the tag of its last suspension would
/// name values the poll has moved or dropped since. A generator has `GEN_RUNNING`. No program is
/// known that unwinds through such a call (review of #3180), so no test pins this store.
const POLLING: i128 = 0x7FFF_FFFD;

/// Layout facts of a compiled async function instance, known once its poll function is built.
#[derive(Clone, Debug)]
pub(super) struct AsyncInfo {
    pub poll: FuncId,
    pub state: AggId,
    /// Per `FnDef::params` entry (captures first): the state field holding it, if stored.
    pub inputs: Vec<Option<u32>>,
    /// VIR type of the result region at offset 0 (`Result<T, E>` for throwing functions).
    pub result: Ty,
    /// The state field holding the frame of the async context captured where the state was
    /// made (`Frame | null`), in a program that enters a context (context.rs).
    pub ctx: Option<u32>,
}

/// A generator whose body an explicit close runs before its first `next()`.
#[derive(Clone, Copy)]
pub(super) struct Unstarted {
    /// Whether such a close runs the body.
    flag: Local,
    /// Where the body starts.
    start: BlockId,
    /// The body's first `if` read the flag.
    asked: bool,
}

/// Per-function state while lowering a poll function.
pub(super) struct AsyncCx {
    state: Local,
    cx: Local,
    /// Entry dispatch: (tag, block).
    cases: Vec<(i128, BlockId)>,
    next_tag: i128,
    /// The resume function of a generator (generator.rs): `yield`s suspend, results are
    /// `GEN_DONE` / `GEN_YIELDED` / `GEN_THREW`.
    generator: bool,
    /// The poll function of an async generator: also `await`s suspend (PENDING, 0), and the
    /// results are the `GEN_*` codes plus one (generator.rs `gen_code`).
    async_gen: bool,
    /// Lowering a generator's close path (generator.rs `close_block`): a `return` in a `finally`
    /// it runs ends the close with `GEN_RETURNED`, so `return(v)` through `any` gives
    /// `undefined` as JavaScript does.
    closing: bool,
    /// Of a generator that an explicit close runs before it started (generator.rs
    /// `close_unstarted`).
    unstarted: Option<Unstarted>,
    /// The locals holding the parameters and captures, which the state gives the body
    /// (spill.rs stores them): nothing in the body assigns them.
    inputs: Vec<Local>,
    /// The context frame the state holds and the word it replaced at entry (context.rs).
    ctx: Option<context::PollCtx>,
    /// A slot method of an object literal that awaits the promise of the function in its field
    /// (sema's `await_forwarded`): in JS the literal's method is that function, so its `await`
    /// takes no step (#3277).
    forwarder: bool,
    /// The locals holding the state of an awaited call (suspend.rs `await_child`): writing its
    /// tag starts it anew, which lets the states of a loop's awaits share bytes (spill
    /// flow.rs `ends_value`).
    awaited: Vec<Local>,
    /// In `velt dev`, how many swaps of functions there were when the body began (suspend.rs
    /// `note_swaps`).
    swaps: Option<Local>,
    /// In `velt dev`, the word that counts the living values of the closure this is the body of, which
    /// its states count in too (closure/living.rs).
    living: Option<vir::StaticId>,
}

impl AsyncCx {
    /// Is a generator's close path being lowered?
    pub(super) fn closing(&self) -> bool {
        self.closing
    }

    /// [`AsyncCx::living`].
    pub(super) fn living(&self) -> Option<vir::StaticId> {
        self.living
    }
}

impl Cx<'_> {
    /// The awaited result type `T` of an async function (`ret` is `Promise<T>`, or `T`).
    pub(super) fn async_result(&self, f: &FnDef) -> TyId {
        match self.raw_kind(f.ret) {
            TyKind::Promise(t, _) => *t,
            _ => f.ret,
        }
    }

    /// Layout of `def<targs>`'s state, building its poll function now if needed. `None` while
    /// that poll function is itself being built (a recursive await), so callers box instead.
    pub(super) fn async_info(&mut self, def: DefId, targs: &[TyId]) -> Option<AsyncInfo> {
        let info = crate::lower::record::answer("frame", (def, targs), |_| {
            self.find_async_info(def, targs)
        });
        if info.is_none() {
            // It is being built: one that calls itself through others, begun at any of them.
            crate::lower::record::own("a frame that is being built");
        }
        info
    }

    fn find_async_info(&mut self, def: DefId, targs: &[TyId]) -> Option<AsyncInfo> {
        let key = (def, targs.to_vec());
        if let Some(i) = self.asyncs.get(&key) {
            super::module_state::waves::wave_asked("frame", &key);
            return Some(i.clone());
        }
        let work = Work::Poll(def, targs.to_vec());
        let fid = self.func(work.clone());
        self.build_now(fid, &work);
        self.asyncs.get(&key).cloned()
    }

    /// Result type and thrown type of a *call* of `f`: an async function's call yields
    /// `Promise<T, E>` and never throws (its errors surface at `await`). For the type arguments
    /// `targs`.
    pub(super) fn call_sig(&mut self, d: DefId, targs: &[TyId]) -> (TyId, Option<TyId>) {
        let f = self.fn_def(d);
        if f.is_generator {
            // The call creates the generator; its errors come out of `next()`.
            return (self.subst(f.ret, targs), None);
        }
        if f.is_async {
            let r = self.async_result(f);
            let never = self.intern(TyKind::Never);
            let p = self.intern(TyKind::Promise(r, f.throws.unwrap_or(never)));
            (self.subst(p, targs), None)
        } else {
            (self.subst(f.ret, targs), self.own_throws(d, targs))
        }
    }

    /// Is `def` a compiled async function (not an async generator)?
    pub(super) fn is_async_fn(&self, def: DefId) -> bool {
        matches!(self.hir.def(def), hir::Def::Fn(f) if f.is_async && !f.is_generator)
    }

    /// Build `f$poll` and record the state layout in `asyncs`.
    fn poll_fn(&mut self, def: DefId, targs: &[TyId]) -> vir::Function {
        let f = self.fn_def(def);
        let mut sketched = None;
        let (mut func, inputs, result, ctx, awaited) = {
            let mut lw = FnLower::bare(self, targs.to_vec());
            // A generator that a `read` may run counts what the lock holds by read mode's rules
            // there: its code asks at each step. An async function runs in no read, where nothing
            // awaits.
            if f.is_generator && !f.is_async && lw.cx.generator_asks(def) {
                lw.mode = LkMode::Checked;
            }
            let inputs = lw.lower_poll_body(def, f);
            let result = lw.result_region();
            let ctx = lw.asyncx.as_ref().and_then(|a| a.ctx).map(|c| c.frame);
            let awaited = lw.asyncx.as_mut().map(|a| std::mem::take(&mut a.awaited));
            let sym = format!("{}$poll", lw.cx.instance_symbol(&f.name, targs));
            if lw.cx.sketches() {
                sketched = Some(lw.locals.iter().map(|l| l.ty).collect::<Vec<_>>());
            }
            (
                lw.finish(sym, vec![Ty::Ptr, Ty::Ptr], Ty::U32),
                inputs,
                result,
                ctx,
                awaited.unwrap_or_default(),
            )
        };
        let mut stored: Vec<Local> = inputs.iter().flatten().copied().collect();
        stored.extend(ctx);
        let (state, fields) = match &sketched {
            Some(locals) => spill::sketch(self, locals, result, &f.name, &stored),
            None => spill::spill(self, &mut func, result, &f.name, &stored, &awaited),
        };
        func.is_poll = true;
        func.param_attrs = self.poll_param_attrs(state);
        let inputs = inputs
            .into_iter()
            .map(|l| l.and_then(|l| fields.get(&l).copied()))
            .collect();
        let poll = self.func(Work::Poll(def, targs.to_vec()));
        let info = AsyncInfo {
            poll,
            state,
            inputs,
            result,
            ctx: ctx.and_then(|l| fields.get(&l).copied()),
        };
        // Whoever creates it goes by this. The state of a body thrown away is another.
        let sketches = self.sketches();
        record::asked("sketches", || ().say(), || sketches.say());
        record::named("frame_is", || (def, targs, &info).say());
        super::module_state::waves::wave_told("frame", &(def, targs.to_vec()));
        self.asyncs.insert((def, targs.to_vec()), info);
        func
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    pub(super) fn build_poll(cx: &'c mut Cx<'h>, def: DefId, targs: &[TyId]) -> vir::Function {
        cx.poll_fn(def, targs)
    }

    /// Params `(state, cx)`, the dispatch switch, then the body. Returns the VIR local of each
    /// input (param/capture) for the state layout.
    fn lower_poll_body(&mut self, def: DefId, f: &FnDef) -> Vec<Option<Local>> {
        let state = self.new_local(Ty::Ptr, Some("state".into()));
        let cx = self.new_local(Ty::Ptr, Some("cx".into()));
        let targs = self.targs.clone();
        let result = match f.is_generator {
            true => self.cx.gen_args(f, &targs).0,
            false => self.cx.async_result(f),
        };
        self.ret_ty = Some(self.sub(result));
        self.set_throws(def, &targs);
        let one = self.cx.hir.types().one_error.is_some();
        let told = !f.is_generator || one;
        if told && self.throws.is_some() && !self.cx.body_throws(def) {
            // Its promise has room for an error, for others of its type: who awaits a call of it
            // looks for none (`calm_call`), so one that leaves it was missed all the same. So is one
            // of a generator's steps: who reads it looks for none.
            self.never_throws = self.cx.type_throws(def, &targs);
        }
        self.entry_no_steps = self.cx.hir.is_entry(def) && self.cx.entry_takes_no_steps();
        self.out_ptr = Some(state);
        let start = self.new_block();
        self.live[start.0 as usize] = true;
        // The methods of an object literal's struct (named `<I> literal`) are its slots: what the
        // literal writes are function values in its fields.
        let forwarder = !f.is_generator
            && f.self_ty.is_some_and(|t| match self.cx.kind(t) {
                TyKind::Adt(d, _) => self.cx.adt_def(d).name.ends_with(" literal"),
                _ => false,
            });
        // A first `next()` clears the flag an explicit close sets.
        let (mut entry, mut unstarted) = (start, None);
        if Self::closes_unstarted(f) {
            entry = self.new_block();
            self.live[entry.0 as usize] = true;
            self.switch_to(entry);
            let flag = self.temp(Ty::Bool);
            let no = Operand::Const(vir::Const::Bool(false), Ty::Bool);
            self.assign(Place::local(flag), Rvalue::Use(no));
            self.goto(start);
            unstarted = Some(Unstarted {
                flag,
                start,
                asked: false,
            });
        }
        let living = self.cx.living_state(def);
        self.asyncx = Some(AsyncCx {
            living,
            forwarder,
            state,
            cx,
            unstarted,
            cases: vec![(0, entry)],
            next_tag: 1,
            generator: f.is_generator,
            async_gen: f.is_generator && f.is_async,
            closing: false,
            inputs: vec![],
            ctx: None,
            awaited: vec![],
            swaps: None,
        });
        self.switch_to(start);
        if f.is_generator {
            self.set_tag(generator::GEN_RUNNING);
        }
        let hir = self.cx.hir;
        let mut pick = |c: &hir::Expr| self.const_cond(c);
        let scan = FlagScan::run_picking(hir, &f.body, &f.let_go, Some(&mut pick));
        self.ref_bindings = scan.ref_bindings.iter().copied().collect();
        self.epoch_exempt = f.name.starts_with(super::epoch_sections::EPOCH_MODULE);
        let inputs = self.declare_async_locals(def, f);
        self.actx().inputs = inputs.iter().flatten().copied().collect();
        self.declare_context(scan.awaits);
        if let Some(c) = self.actx().ctx {
            self.actx().inputs.push(c.frame);
        }
        self.declare_drop_flags(f, &scan);
        self.note_swaps(f, scan.awaits);
        self.lower_body(f);
        self.context_check_suspends(scan.awaits);
        self.emit_dispatch();
        self.context_restores();
        inputs
    }

    /// Params and captures are values stored in the state (owned/copied), or pointers for
    /// borrowed aggregates; every other local is declared as in a sync function. A rest tuple
    /// the constructor builds from its elements (`ctor.rs`) is owned by the state, whatever
    /// its mode: no caller holds it.
    fn declare_async_locals(&mut self, def: DefId, f: &FnDef) -> Vec<Option<Local>> {
        let mut info: Vec<Option<LInfo>> = f.body.locals.iter().map(|_| None).collect();
        let modes: FxHashMap<hir::LocalId, PassMode> =
            f.captures.iter().map(|c| (c.inner, c.mode)).collect();
        let mut inputs = vec![];
        for p in &f.params {
            let mode = match self.rest_tuple_of(def, f, p) {
                Some(_) => PassMode::Owned,
                None => modes.get(&p.local).copied().unwrap_or(p.mode),
            };
            let name = f.body.locals[p.local.0 as usize].name.clone();
            let ty = self.sub(p.ty);
            let by_ref = matches!(mode, PassMode::Borrow | PassMode::BorrowMut);
            let captured = modes.contains_key(&p.local);
            // A capture of a `weak` variable holds its slot word (weak_captures.rs).
            let weak = (captured && f.body.locals[p.local.0 as usize].weak).then_some(ty);
            if captured && !by_ref && f.body.locals[p.local.0 as usize].boxed {
                inputs.push(self.declare_cell_capture(&mut info, p.local, ty, name));
                if let Some(li) = info[p.local.0 as usize].as_mut() {
                    li.weak = weak;
                }
                continue;
            }
            let (vir, indirect) = match self.cx.ty(ty) {
                Ty::Unit => (None, false),
                Ty::Agg(_) if by_ref => (Some(self.new_local(Ty::Ptr, Some(name))), true),
                t => (Some(self.new_local(t, Some(name))), false),
            };
            // A copy with a counted tuple in it holds a share (ctor.rs `capture_copy`).
            let droppable = !by_ref && vir.is_some() && self.cx.tracked(ty);
            let mut li = LInfo::new(vir, ty, indirect, droppable, LState::Init);
            li.weak = weak;
            info[p.local.0 as usize] = Some(li);
            inputs.push(vir);
        }
        self.declare_body_locals(f, info);
        inputs
    }

    /// A captured variable that lives in a shared cell (cells.rs): the state holds the cell
    /// pointer (`ctor.rs` `take_capture`), every access goes through it, and dropping the state
    /// releases it.
    fn declare_cell_capture(
        &mut self,
        info: &mut [Option<LInfo>],
        l: hir::LocalId,
        ty: TyId,
        name: String,
    ) -> Option<Local> {
        let vir = (self.cx.ty(ty) != Ty::Unit).then(|| self.new_local(Ty::Ptr, Some(name)));
        let mut li = LInfo::new(vir, ty, true, vir.is_some(), LState::Init);
        li.cell = vir.is_some();
        li.in_cell = vir.is_some();
        info[l.0 as usize] = Some(li);
        vir
    }

    /// VIR type of the result region at offset 0 of the state.
    fn result_region(&mut self) -> Ty {
        let ret = self.ret_ty.unwrap_or_else(|| super::ice("ret"));
        let throws = match self.in_generator() {
            true => Some(self.cx.gen_slot_error(self.throws)),
            false => self.throws,
        };
        match throws {
            Some(e) => {
                let r = self.cx.intern(TyKind::Result(ret, e));
                self.cx.ty(r)
            }
            None => self.cx.ty(ret),
        }
    }

    /// The locals of a poll function's parameters and captures (empty outside one): values the
    /// state gives the body, so a copy of the body made later (view_unswitch/mod.rs) keeps them.
    pub(super) fn poll_inputs(&self) -> Vec<Local> {
        self.asyncx.as_ref().map_or(vec![], |a| a.inputs.clone())
    }

    fn actx(&mut self) -> &mut AsyncCx {
        self.asyncx
            .as_mut()
            .unwrap_or_else(|| super::ice("suspension outside a poll function"))
    }

    /// `state.tag` (the state layout is patched in by spill.rs).
    fn tag_place(&mut self) -> Place {
        Place {
            local: self.actx().state,
            proj: [Proj::Deref(Ty::Agg(PLACEHOLDER)), Proj::Field(0)].into(),
        }
    }

    /// The `cx` param of the poll function.
    ///
    /// While an inline `Promise.all` has children started, an `await` of a later element polls
    /// with a copy, as they do: yields made with the task's own cx are taken to have none beside
    /// them (sched_yield.velt `rootYield`), so the children's would take this one's turns.
    fn poll_cx(&mut self) -> Operand {
        if self.joins.iter().any(|j| !j.is_empty()) {
            return self.child_cx();
        }
        Operand::Copy(Place::local(self.actx().cx))
    }

    fn set_tag(&mut self, tag: i128) {
        let p = self.tag_place();
        self.assign(p, Rvalue::Use(cint(tag, Ty::U32)));
    }

    /// The state is finished: nothing of it runs again.
    fn end_state(&mut self) {
        self.set_tag(DONE);
        self.note_state_ended();
    }

    /// Terminator of a completed body: the result is stored, report READY (a generator: DONE).
    pub(super) fn finish_poll(&mut self) {
        self.context_release();
        self.end_state();
        let ready = if self.in_generator() {
            match self.actx().closing {
                true => self.gen_code(generator::GEN_RETURNED),
                false => self.gen_code(generator::GEN_DONE),
            }
        } else {
            1
        };
        self.terminate(Terminator::Return(cint(ready, Ty::U32)));
    }

    /// End of a generator's close path that no `return` of its own ended (`closing`).
    pub(in crate::lower) fn finish_close(&mut self) {
        let closing = std::mem::replace(&mut self.actx().closing, false);
        self.finish_poll();
        self.actx().closing = closing;
    }

    /// Terminator of a body that threw (`Err` stored): READY, or a generator's THREW.
    pub(in crate::lower) fn finish_poll_err(&mut self) {
        if !self.in_generator() {
            return self.finish_poll();
        }
        self.end_state();
        let threw = self.gen_code(generator::GEN_THREW);
        self.terminate(Terminator::Return(cint(threw, Ty::U32)));
    }

    /// Dispatch cases of a cancel block `d` of suspension `k`: `DROP_BIT | k`, and for an async
    /// generator also `CLOSE_BIT | k` (closing it while it awaits cancels the await).
    fn cancel_cases(&mut self, k: i128, d: BlockId) {
        let a = self.actx();
        a.cases.push((DROP_BIT | k, d));
        if a.async_gen {
            a.cases.push((CLOSE_BIT | k, d));
        }
    }

    /// End of a cancel block: in an async generator, which may be polled again (`next()` after
    /// a closing `return()`), it is DONE.
    pub(in crate::lower) fn finish_cancel(&mut self) {
        self.context_release();
        if !self.actx().async_gen {
            self.note_state_ended();
            return self.terminate(Terminator::Return(cint(0, Ty::U32)));
        }
        self.end_state();
        let done = self.gen_code(generator::GEN_DONE);
        self.terminate(Terminator::Return(cint(done, Ty::U32)));
    }

    /// Cancellation before the first poll: drop the owned inputs (their drop flags, if any,
    /// are not initialized yet, but all inputs are owned at that point).
    pub(super) fn cancel_before_start(&mut self, f: &FnDef) {
        let saved = self.cur;
        let d = self.new_block();
        self.live[d.0 as usize] = true;
        self.switch_to(d);
        self.drop_inputs(f);
        self.context_release();
        // Finished: a generator closed before it started is done (`next()` after `return()`).
        // A cancelled async function is never polled again: its tag can stay.
        let done = match self.in_generator() {
            true => {
                self.end_state();
                self.gen_code(generator::GEN_DONE)
            }
            false => {
                self.note_state_ended();
                0
            }
        };
        self.terminate(Terminator::Return(cint(done, Ty::U32)));
        self.switch_to(saved);
        self.cancel_cases(0, d);
        self.close_unstarted(d);
        if self.in_generator() {
            self.throw_start_cases(f);
            self.trace_start_case(f);
        }
    }

    /// Drop the owned inputs of a state machine that has not started. What the body's scopes
    /// own does not hold here (the drop flags are not set yet), so a pad of one of these drops
    /// must not read it: the inputs not dropped yet are the only things owned, each until its
    /// own drop begins.
    fn drop_inputs(&mut self, f: &FnDef) {
        let outer = std::mem::take(&mut self.scopes);
        self.push_scope(super::ScopeKind::Block);
        let mut owned = vec![];
        for p in f.params.iter().rev() {
            let info = &self.info[p.local.0 as usize];
            if !info.cell && info.droppable {
                let ty = info.ty;
                let place = self.local_place(p.local);
                self.own_place(place.clone(), ty);
                owned.push((p.local, place, ty));
            }
        }
        for p in &f.params {
            let info = &self.info[p.local.0 as usize];
            if info.cell {
                // A capture held in a shared cell (a generator closure's variable assigned
                // after the capture): release the state's reference to the cell, as the
                // started paths do, not the value inside it.
                self.release_cell(p.local);
            } else if let Some((_, place, ty)) = owned.iter().find(|(l, ..)| *l == p.local) {
                let (place, ty) = (place.clone(), *ty);
                self.take_temp(&place);
                match self.info[p.local.0 as usize].weak {
                    Some(read) => self.weak_field_drop(place, read),
                    None => self.drop_glue(place, ty),
                }
            }
        }
        self.scopes = outer;
    }

    /// Fill the entry block: `switch state.tag`.
    fn emit_dispatch(&mut self) {
        self.switch_to(BlockId(0));
        let tp = self.tag_place();
        let tag = self.rvalue_temp(Ty::U32, Rvalue::Use(Operand::Copy(tp)));
        if self.in_generator() {
            self.running_case();
            self.switch_to(BlockId(0));
        }
        if self.actx().async_gen {
            self.done_case();
            self.switch_to(BlockId(0));
        }
        let other = self.new_block();
        let mut cases = std::mem::take(&mut self.actx().cases);
        if !self.in_generator() && self.cx.unwind_pads() {
            // The start and each resume go through a block of their own that marks the state
            // as being polled (`POLLING`); a cancellation runs drops only.
            for (k, b) in &mut cases {
                if *k & (DROP_BIT | CLOSE_BIT) == 0 {
                    let mark = self.new_block();
                    self.live[mark.0 as usize] = true;
                    self.switch_to(mark);
                    self.set_tag(POLLING);
                    self.goto(*b);
                    *b = mark;
                }
            }
            self.switch_to(BlockId(0));
        }
        // Every case enters the state's context first (context.rs).
        for (_, b) in &mut cases {
            *b = self.context_entry(*b);
        }
        let default = self.context_entry(other);
        self.switch_to(BlockId(0));
        self.terminate(Terminator::Switch {
            value: tag,
            cases,
            default,
        });
        self.switch_to(other);
        self.terminate(Terminator::Return(cint(0, Ty::U32)));
    }
}
