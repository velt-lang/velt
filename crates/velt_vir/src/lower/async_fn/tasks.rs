//! Task and promise intrinsics (https://veltlang.com/docs/reference/async/): `spawn` (spawn.rs), `sleep`,
//! `yieldNow()` as a value, `Promise.all`, `performance.now()`, `Date.now()`. Shared-state
//! intrinsics are in sync.rs.
//!
//! `Promise.all(ps)` as a value hands the futures to the executor's join (`schedAll`, with `T`'s
//! drop glue when `T` needs dropping), which moves child `i`'s result to
//! `results + i * size(T)`, and wraps it in a small compiled future whose result is the `T[]`
//! over that buffer (`AllPoll`/`AllDrop`): the wrapper state is
//! `{ result: T[] @0, inner: VeltFut* }`, boxed like any promise value. Promises that can
//! reject go to its rejecting form (`reject` set) instead, which settles at the first rejection
//! (all_settle.rs). `await Promise.all([…])` of an array literal of promises that cannot reject
//! is compiled inline instead (all.rs).

use velt_sema::hir::{self, Intrinsic, TyId, TyKind};

use velt_common::std_hooks::Construct;

use super::hand::STAYS;
use crate::lower::hook_calls as hooks;
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::rt::Rt;
use crate::lower::{cfunc, cint, ice, unit, Cx, FnLower, Glue, Work};
use crate::vir::{AggId, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// `{ result: T[], inner: ptr }` state of the `Promise.all` wrapper future.
    fn all_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.all_wrap {
            return a;
        }
        let arr = self.array_agg();
        let a = self.new_agg("promise.all".into(), &[Ty::Agg(arr), Ty::Ptr]);
        self.lay.all_wrap = Some(a);
        a
    }

    /// The wrapper state of `Promise.all` whose children leave `slot` (`all_join`).
    /// As `build_all_poll` chooses: a `Result` slot settles the buffer.
    pub(in crate::lower) fn all_state_agg(&mut self, slot: TyId) -> AggId {
        crate::lower::record::answer("all_state", slot, |_| self.find_all_state_agg(slot))
    }

    fn find_all_state_agg(&mut self, slot: TyId) -> AggId {
        match self.kind(slot) {
            TyKind::Result(..) => self.settle_agg(slot),
            _ => self.all_agg(),
        }
    }

    /// `T` of a `Promise<T, E>` type.
    pub(in crate::lower) fn promise_result(&self, t: TyId) -> TyId {
        match self.raw_kind(t) {
            TyKind::Promise(r, _) => *r,
            k => ice(format_args!("expected a promise type, found {k:?}")),
        }
    }

    /// `E` of a concrete `Promise<T, E>` type, `None` when it cannot reject.
    pub(in crate::lower) fn promise_error(&mut self, t: TyId) -> Option<TyId> {
        match self.kind(t) {
            TyKind::Promise(_, e) => self.error_ty(Some(e)),
            k => ice(format_args!("expected a promise type, found {k:?}")),
        }
    }

    /// Type of a promise value's result slot (`+16`): `Result<T, E>` when it can reject.
    pub(in crate::lower) fn promise_slot(&mut self, t: TyId) -> TyId {
        let r = self.promise_result(t);
        match self.promise_error(t) {
            Some(e) => self.intern(TyKind::Result(r, e)),
            None => r,
        }
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// M3 intrinsics; `ty` is the call's type.
    pub(in crate::lower) fn async_intrinsic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        use Intrinsic as I;
        match (i, args) {
            (I::Spawn, [p]) => self.spawn(p, None, ty, false, false),
            (I::Spawn, [p, worker]) => self.spawn(p, Some(worker), ty, false, false),
            (I::SpawnHandled, [p]) => self.spawn(p, None, ty, false, true),
            // The operand as `await` takes it: a call's lazy box, never started here, owned.
            (I::PromiseLazy, [p]) => {
                let v = self.take_promise(p);
                self.own_value(v, ty)
            }
            (I::PromisesHandled, [ps]) => self.promises_handled(ps),
            (I::Sleep, [ms]) => {
                let raw = std::mem::take(&mut self.raw_leaf);
                let v = self.expr(ms);
                let from = self.vty(ms.ty);
                let v = self.cast_to(v, from, Ty::I64);
                let d = self.temp(Ty::Ptr);
                self.sched_job(Job::Sleep, vec![v], Some(Place::local(d)));
                self.leaf_promise(d, ty, raw)
            }
            (I::YieldNow, []) => {
                let d = self.temp(Ty::Ptr);
                self.sched_job(Job::YieldNowFut, vec![], Some(Place::local(d)));
                self.leaf_promise(d, ty, false)
            }
            (I::PromiseAll, [ps]) => self.promise_all(ps, ty),
            (I::PromiseRace, [ps]) => self.promise_race(ps, ty, false),
            (I::PromiseAny, [ps]) => self.promise_race(ps, ty, true),
            // std's clocks (std/lang/hooks/clock.velt): scalars, nothing to own.
            (I::PerfNow, []) => hooks::perf_now(self, Construct::Clock).emit(self).op(),
            (I::DateNow, []) => hooks::date_now(self, Construct::Clock).emit(self).op(),
            (I::PromiseWiden, [p]) => self.promise_widen(p, ty, false),
            (I::PromiseSame, [q, p]) => self.promise_same(q, p, ty, false),
            _ => self.sync_intrinsic(i, args, ty),
        }
    }

    /// The executor's job `r`, whose result is a scalar: an owned value of type `ty`.
    pub(super) fn job_value(&mut self, r: Job, args: Vec<Operand>, ty: TyId) -> Operand {
        let d = self.temp(r.ret());
        self.sched_job(r, args, Some(Place::local(d)));
        let ty = self.sub(ty);
        self.owned_result(Some(d), ty)
    }

    /// `Promise.all(ps)` (see module docs): its wrapper state, boxed as a heap future.
    fn promise_all(&mut self, ps: &hir::Expr, ty: TyId) -> Operand {
        match self.all_join(ps) {
            Some((w, slot)) => self.all_boxed(w, slot, ty),
            None => unit(),
        }
    }

    /// The wrapper state `w` of a `Promise.all` (`all_join`) of type `ty`, boxed.
    pub(super) fn all_boxed(&mut self, w: crate::vir::Local, slot: TyId, ty: TyId) -> Operand {
        let wa = self.cx.all_state_agg(slot);
        let (size, align) = self.cx.size_align(Ty::Agg(wa));
        let poll = cfunc(self.cx.func(Work::AllPoll(slot)));
        let drop = cfunc(self.cx.func(Work::AllDrop(slot)));
        let wp = self.addr(Place::local(w));
        // Its inputs run on this task, which may hold what they gave, unless it is nothing counted:
        // the array of the results is made for whoever awaits it.
        let stays = match self.cx.holds_counted(slot) {
            true => STAYS,
            false => 0,
        };
        let args = vec![
            poll,
            drop,
            wp,
            cint(size as i128, Ty::U64),
            cint(align as i128 | stays, Ty::U64),
        ];
        self.job_value(Job::FutBox, args, ty)
    }

    /// The join of `Promise.all(ps)` (`schedAll`) in its wrapper state, a local of the
    /// aggregate `all_state_agg(slot)` that `Work::AllPoll(slot)` polls and `Work::AllDrop(slot)`
    /// drops, and `slot`, what each child leaves in its slot (`Result<T, E>` when it can reject;
    /// `None` when evaluating `ps` diverges).
    pub(super) fn all_join(&mut self, ps: &hir::Expr) -> Option<(crate::vir::Local, TyId)> {
        let aty = self.sub(ps.ty);
        let pel = self.elem_ty(aty);
        let elem = self.cx.promise_slot(pel);
        let ap = self.promise_array(ps, aty, pel)?;
        let arr_agg = self.cx.array_agg();
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&ap, Proj::Field(1)))),
        );
        // The buffer becomes a `T[]` (or is freed as a slot array), so it is laid out as one.
        let (stride, align) = self.stride(elem);
        let buf = self.results_buffer(n.clone(), stride, align);
        let inner = self.temp(Ty::Ptr);
        let futs = Operand::Copy(proj(&ap, Proj::Field(0)));
        self.mark_handled(futs.clone(), n.clone(), pel, elem);
        let mut args = vec![futs, n.clone(), cint(stride as i128, Ty::U64), buf.clone()];
        let can_reject = self.cx.promise_error(pel).is_some();
        let rt = match self.result_drop_fn(elem) {
            Some(d) => {
                args.push(d);
                if can_reject {
                    Job::AllOrReject
                } else {
                    Job::AllWithDrop
                }
            }
            None if can_reject => {
                args.push(cint(0, Ty::Ptr));
                Job::AllOrReject
            }
            None => Job::All,
        };
        self.sched_job(rt, args, Some(Place::local(inner)));
        // The runtime owns the futures now; only the pointer array is ours to free.
        self.free_buffer(&ap, pel);
        let inner = Operand::Copy(Place::local(inner));
        if can_reject {
            return Some((self.settling_state(elem, inner, (buf, n)), elem));
        }
        let wa = self.cx.all_agg();
        let w = self.temp(Ty::Agg(wa));
        let result = Rvalue::Aggregate(arr_agg, vec![buf, n.clone(), n]);
        self.assign(proj(&Place::local(w), Proj::Field(0)), result);
        self.assign(proj(&Place::local(w), Proj::Field(1)), Rvalue::Use(inner));
        Some((w, elem))
    }

    /// The inline `{ data, len, cap }` header of the promise array `ps` (type `aty`, element
    /// `pel`), whose promises the caller hands to the runtime (`None` when evaluating `ps`
    /// diverges). A boxed array (one the program shares: `loads` still read after
    /// `Promise.all(loads)`) keeps its promises, as in JS: the header is a copy whose elements
    /// share them, and the box reference is released at the end of the statement.
    fn promise_array(&mut self, ps: &hir::Expr, aty: TyId, pel: TyId) -> Option<Place> {
        let v = self.consume(ps);
        if self.dead() {
            return None;
        }
        let arr_agg = self.cx.array_agg();
        if !self.cx.boxed(aty) {
            return Some(Place::local(self.copy_to_temp(v, Ty::Agg(arr_agg))));
        }
        let b = self.own_value(v, aty);
        let bp = self.place_of(b, aty);
        let src = self.content(&bp, aty);
        let arr = Place::local(self.temp(Ty::Agg(arr_agg)));
        self.clone_array(&src, &arr, pel);
        Some(arr)
    }

    /// `Promise.race(ps)`: the executor's race (`schedRace`) takes the futures and moves the
    /// winner's result slot (`Result<T, E>` when they can reject: awaiting the race rethrows) into
    /// its own; only the pointer array is freed here. `first_ok` (`Promise.any`): the race skips
    /// rejections while other promises are running.
    fn promise_race(&mut self, ps: &hir::Expr, ty: TyId, first_ok: bool) -> Operand {
        let aty = self.sub(ps.ty);
        let pel = self.elem_ty(aty);
        let elem = self.cx.promise_slot(pel);
        // Promises that cannot reject have plain `T` slots: the first to settle fulfilled.
        let first_ok = first_ok && self.cx.promise_error(pel).is_some();
        let Some(ap) = self.promise_array(ps, aty, pel) else {
            return unit();
        };
        let futs = Operand::Copy(proj(&ap, Proj::Field(0)));
        let n = Operand::Copy(proj(&ap, Proj::Field(1)));
        let et = self.cx.ty(elem);
        let size = cint(self.cx.size_align(et).0 as i128, Ty::U64);
        self.mark_handled(futs.clone(), n.clone(), pel, elem);
        let d = self.temp(Ty::Ptr);
        if first_ok {
            let drop = self
                .result_drop_fn(elem)
                .unwrap_or_else(|| cint(0, Ty::Ptr));
            let args = vec![futs, n, size, drop];
            self.sched_job(Job::RaceOk, args, Some(Place::local(d)));
        } else {
            let mut args = vec![futs, n, size];
            // The race drops the winner it holds when it is dropped in its reaction step
            // (sched_race.velt `raceDrop`, #4229).
            if let Some(drop) = self.result_drop_fn(elem) {
                args.push(drop);
            }
            self.sched_job(Job::Race, args, Some(Place::local(d)));
        }
        self.free_buffer(&ap, pel);
        let ty = self.sub(ty);
        self.owned_result(Some(d), ty)
    }

    /// `promisesHandled(ps)`: [`Self::mark_handled`] for the promises of the array `ps`, which
    /// stay in it: std's `Promise.any` races a promise around each.
    fn promises_handled(&mut self, ps: &hir::Expr) -> Operand {
        let aty = self.sub(ps.ty);
        let pel = self.elem_ty(aty);
        let slot = self.cx.promise_slot(pel);
        let v = self.expr(ps);
        if self.dead() {
            return unit();
        }
        let p = self.place_of(v, aty);
        let arr = self.content(&p, aty);
        let futs = Operand::Copy(proj(&arr, Proj::Field(0)));
        let n = Operand::Copy(proj(&arr, Proj::Field(1)));
        self.mark_handled(futs, n, pel, slot);
        unit()
    }

    /// The combinator handles the rejections of the `n` promises at `futs` (element type
    /// `pel`, slot type `slot`): one that loses or is left behind and rejects later is dropped
    /// quietly, not reported as uncaught (JS attaches handlers to every input).
    fn mark_handled(&mut self, futs: Operand, n: Operand, pel: TyId, slot: TyId) {
        if self.cx.promise_error(pel).is_none() {
            return;
        }
        let drop = self
            .result_drop_fn(slot)
            .unwrap_or_else(|| cint(0, Ty::Ptr));
        self.sched_job(Job::FutsHandled, vec![futs, n, drop], None);
    }

    /// Address of a `(slot: ptr)` function dropping a `T` in place, if `T` needs dropping (the
    /// runtime drops finished results of a cancelled `Promise.all` with it).
    pub(in crate::lower) fn result_drop_fn(&mut self, t: TyId) -> Option<Operand> {
        if !self.cx.needs_drop(t) {
            return None;
        }
        Some(match self.cx.kind(t) {
            TyKind::Str => self.str_drop_fn(),
            _ => cfunc(self.cx.func(Work::Glue(Glue::Drop, t))),
        })
    }

    /// Heap buffer for `n` results (null when `n == 0`, like an empty array).
    pub(super) fn results_buffer(&mut self, n: Operand, stride: u32, align: u32) -> Operand {
        let buf = self.temp(Ty::Ptr);
        self.assign(Place::local(buf), Rvalue::Use(cint(0, Ty::Ptr)));
        let (alloc_bb, join) = (self.new_block(), self.new_block());
        let some = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, n.clone(), cint(0, Ty::U64)),
        );
        self.branch(some, alloc_bb, join);
        self.switch_to(alloc_bb);
        let size = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, n, cint(stride as i128, Ty::U64)),
        );
        let args = vec![size, cint(align as i128, Ty::U64)];
        self.call_rt(Rt::Alloc, args, Some(Place::local(buf)));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(buf))
    }

    /// `(state, cx) -> u32` of the `Promise.all` wrapper: ready when the inner future is.
    pub(in crate::lower) fn build_all_poll(cx: &'c mut Cx<'h>, elem: TyId) -> Function {
        if matches!(cx.kind(elem), TyKind::Result(..)) {
            return Self::build_settle_poll(cx, elem);
        }
        let wa = cx.all_agg();
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let cxl = lw.new_local(Ty::Ptr, Some("cx".into()));
        let inner = Operand::Copy(proj(
            &proj(&Place::local(st), Proj::Deref(Ty::Agg(wa))),
            Proj::Field(1),
        ));
        let r = lw.temp(Ty::U32);
        let args = vec![inner.clone(), Operand::Copy(Place::local(cxl))];
        lw.fut_poll_call(args, Place::local(r));
        let (pend, ready) = (lw.new_block(), lw.new_block());
        let pending = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(r)), cint(0, Ty::U32)),
        );
        lw.branch(pending, pend, ready);
        lw.switch_to(pend);
        lw.terminate(Terminator::Return(cint(0, Ty::U32)));
        lw.switch_to(ready);
        lw.fut_drop_call(vec![inner]);
        let aty = lw.cx.intern(TyKind::Array(elem));
        if lw.cx.boxed(aty) {
            // The awaiter reads a boxed array: replace the header by a box holding it.
            let hdr = proj(
                &proj(&Place::local(st), Proj::Deref(Ty::Agg(wa))),
                Proj::Field(0),
            );
            let v = lw.box_value(Operand::Copy(hdr), aty);
            lw.assign(
                proj(&Place::local(st), Proj::Deref(Ty::Ptr)),
                Rvalue::Use(v),
            );
        }
        lw.terminate(Terminator::Return(cint(1, Ty::U32)));
        let sym = format!("_Gall_poll_{}", lw.cx.type_symbol(elem));
        lw.finish(sym, vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// `(state)` of the `Promise.all` wrapper: cancel the children and free the result buffer
    /// (the join drops the results that already arrived, with the drop glue `schedAll` got).
    pub(in crate::lower) fn build_all_drop(cx: &'c mut Cx<'h>, elem: TyId) -> Function {
        if matches!(cx.kind(elem), TyKind::Result(..)) {
            return Self::build_settle_drop(cx, elem);
        }
        let wa = cx.all_agg();
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(wa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
        lw.fut_drop_call(vec![inner]);
        lw.free_buffer(&proj(&base, Proj::Field(0)), elem);
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("_Gall_drop_{}", lw.cx.type_symbol(elem));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }
}
