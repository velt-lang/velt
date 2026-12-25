//! Combinator promises kept as values (`const all = Promise.all(ps)`, a `Promise.race` that is
//! stored, returned or put in an array) are started at once like any stored promise (start.rs),
//! so a rejection of the combinator itself is reported as uncaught when nobody awaits it. The
//! combinator marks its inputs as handled when it is built (tasks.rs); without the start, a
//! combinator nobody awaits would hide its inputs' rejections and report nothing. An awaited
//! combinator (`await Promise.race(…)`) stays lazy and costs nothing extra; a spawned one is
//! started by the task that made it, whose promises it waits on (`spawned_value`).
//!
//! The start (`schedStart`) only starts compiled heap futures. A `Promise.all` value already is
//! one (tasks.rs); the race's future (`schedRace`) is boxed in a small compiled wrapper first,
//! whose state is `{ result: slot @0, inner: VeltFut* }` (`{ inner }` for a `void` result,
//! #3240): its poll polls `inner` and, once it is ready, moves the race's result slot (+16) into
//! its own and frees `inner`.

use velt_sema::hir::{self, Intrinsic, TyId};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{AggId, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// `{ result: slot, inner: ptr }` state of the wrapper boxing a race over `slot` results,
    /// and the field of `inner`: a `void` result has no field (`{ inner: ptr }`, #3240).
    fn race_box_agg(&mut self, slot: TyId) -> (AggId, u32) {
        let st = self.ty(slot);
        let inner = u32::from(st != Ty::Unit);
        if let Some(&a) = self.lay.race_boxes.get(&slot) {
            return (a, inner);
        }
        let fields: &[Ty] = if inner == 0 {
            &[Ty::Ptr]
        } else {
            &[st, Ty::Ptr]
        };
        let a = self.new_agg("promise.race box".into(), fields);
        self.lay.race_boxes.insert(slot, a);
        (a, inner)
    }
}

/// Is `p` a call of `Promise.race` (or of the race under `Promise.any`)?
pub(super) fn is_race(p: &hir::Expr) -> bool {
    matches!(
        &p.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::PromiseRace | Intrinsic::PromiseAny),
            ..
        }
    )
}

/// In the alignment `schedBox` gets: the promise awaits others that the task making it runs.
pub(super) const STAYS: i128 = 1 << 32;

impl<'c, 'h> FnLower<'c, 'h> {
    /// The combinator promise `v` of concrete type `t` (built by intrinsic `i`) is kept as a
    /// value: the startable heap future to start in its place, or `None` when `i` is not a
    /// combinator and it stays lazy.
    pub(super) fn kept_combinator(&mut self, i: Intrinsic, v: Operand, t: TyId) -> Option<Operand> {
        let race = match i {
            Intrinsic::PromiseAll => false,
            Intrinsic::PromiseRace | Intrinsic::PromiseAny => true,
            _ => return None,
        };
        // One that cannot reject is started too: polled first by whoever awaits it, it would settle
        // without the microtask Node takes for it, and wake nobody else that holds it (#6292).
        // A race is boxed: handed to another task, its result is transferred by the box, a node
        // its own task drives, as the race's children (that executor's nodes) are not the
        // runtime's to mark (sched.velt `schedTransfer`, #2854).
        Some(if race { self.box_race(v, t) } else { v })
    }

    /// The promise `fut` (type `t`) that `spawn(p)` hands to a new task, started first when it is
    /// this task's (`made_here`), as any promise handed over is (glue/transfer.rs
    /// `transfer_promise`): a combinator, boxed first if it is a race, or a lazy `Promise.all`
    /// kept as a value. This task then drives it, and the promises it waits on: the transfer of
    /// its result (`schedTransfer`, set next) runs here as it finishes, before the spawned task
    /// sees objects this one may still use (#160, #2854, #4163).
    pub(super) fn spawned_value(&mut self, p: &hir::Expr, fut: Operand, t: TyId) -> Operand {
        if self.dead() {
            return fut;
        }
        if !self.made_here(p) {
            self.start_staying(p, &fut, t);
            return fut;
        }
        let v = match is_race(p) {
            true => Operand::Copy(Place::local(self.box_race_future(fut, t))),
            false => fut,
        };
        self.start_kept(v.clone(), t);
        v
    }

    /// `spawn(Promise.all(ps))` whose inputs give nothing counted (promise type `t`): the new task
    /// drives the join, and the inputs that run on here are handed over to it (`schedAllHand`);
    /// where one can't be, the join starts here (`spawned_value`). `None` for any other promise.
    pub(super) fn spawned_all(&mut self, p: &hir::Expr, t: TyId) -> Option<Operand> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::PromiseAll),
            args,
        } = &p.kind
        else {
            return None;
        };
        let [ps] = &args[..] else { return None };
        // The array of the results is made for the new task; what the inputs gave may be held here.
        let arr = self.sub(ps.ty);
        let input = self.elem_ty(arr);
        let slot = self.cx.promise_slot(input);
        if self.cx.promise_error(t).is_some() || self.cx.root_holds_counted(slot) {
            return None;
        }
        let Some((w, elem)) = self.all_join(ps) else {
            return Some(unit());
        };
        let join = Operand::Copy(proj(&Place::local(w), Proj::Field(1)));
        let join = self.as_usize(join);
        let handed = hooks::sched_all_hand(self, ty::USize::arg(join))
            .emit(self)
            .op();
        let v = self.all_boxed(w, elem, p.ty);
        let v = self.take_owned(v);
        let (start, on) = (self.new_block(), self.new_block());
        self.branch(handed, on, start);
        self.switch_to(start);
        self.start_kept(v.clone(), t);
        self.goto(on);
        self.switch_to(on);
        Some(v)
    }

    /// The promise `fut` (type `t`) that the call or closure `p` gave for `spawn`, maybe unstarted:
    /// this task starts one that awaits what it runs (`awaits_here`), as `spawned_value` does. The
    /// new task runs any other from its start.
    pub(super) fn start_staying(&mut self, p: &hir::Expr, fut: &Operand, t: TyId) {
        if self.dead() {
            return;
        }
        // Results that hold nothing counted are the new task's own whenever it takes them.
        let slot = self.cx.promise_slot(t);
        if !self.cx.root_holds_counted(slot) {
            return;
        }
        let Some(stays) = self.awaits_here(p, fut) else {
            return;
        };
        let (start, on) = (self.new_block(), self.new_block());
        self.branch(stays, start, on);
        self.switch_to(start);
        self.start_kept(fut.clone(), t);
        self.goto(on);
        self.switch_to(on);
    }

    /// Whether the promise `fut` that `p` gave unstarted awaits promises this task runs: a
    /// `Promise.all` a function returned (lazy_return.rs), a converted promise. `None` when it is a
    /// call of an async function, which awaits nothing yet.
    pub(super) fn awaits_here(&mut self, p: &hir::Expr, fut: &Operand) -> Option<Operand> {
        if !self.may_await_here(p) {
            return None;
        }
        let f = self.as_usize(fut.clone());
        let stays = hooks::sched_stays(self, ty::USize::arg(f)).emit(self).op();
        Some(stays)
    }

    /// May the promise `p` gives unstarted await others: does its function return some call's
    /// promise so, or isn't it known?
    fn may_await_here(&mut self, p: &hir::Expr) -> bool {
        match &p.kind {
            hir::ExprKind::Call { callee, args } => match callee {
                hir::Callee::Def(d, _) => self.cx.returns_lazy(*d),
                hir::Callee::Intrinsic(Intrinsic::PromiseWiden | Intrinsic::PromiseSame) => {
                    args.last().is_some_and(|p| self.may_await_here(p))
                }
                hir::Callee::Intrinsic(_) => false,
                _ => true,
            },
            // (An async one is a task of its own from its start.)
            hir::ExprKind::Closure(d) => !self.cx.is_async_fn(*d),
            _ => false,
        }
    }

    /// Is the promise `p` this task's to drive when it is spawned: anything but a call that
    /// returns it unstarted (start.rs), which the new task runs from its start?
    pub(super) fn made_here(&mut self, p: &hir::Expr) -> bool {
        let hir::ExprKind::Call { callee, args } = &p.kind else {
            return true;
        };
        match callee {
            hir::Callee::Intrinsic(
                Intrinsic::PromiseAll | Intrinsic::PromiseRace | Intrinsic::PromiseAny,
            ) => true,
            hir::Callee::Intrinsic(Intrinsic::PromiseWiden) => {
                args.last().is_some_and(|p| self.made_here(p))
            }
            // Another promise for one this task has, which it awaits there: a conversion by a
            // `then` (same.rs), a cast from `any` (any_promise_cast.rs).
            hir::Callee::Intrinsic(Intrinsic::PromiseSame | Intrinsic::AnyTo) => true,
            hir::Callee::Def(d, _) => {
                !(self.cx.is_async_fn(*d) || self.cx.is_async_host(*d) || self.cx.returns_lazy(*d))
            }
            _ => false,
        }
    }

    /// Starts the promise `v` of type `t`, kept as a value. One that can reject is watched for a
    /// rejection its owner has not claimed by the next microtask checkpoint, reported then as in Node.
    ///
    /// A program with a function type that returns a promise and no promise at all (an optional
    /// `load?: () => Promise<T>` nobody gives) has no executor, and never gets here.
    pub(super) fn start_kept(&mut self, v: Operand, t: TyId) {
        if !self.cx.executor_loaded() {
            return;
        }
        let drop = self.unclaimed_drop_fn(t);
        let start = match self.cx.promise_error(t) {
            Some(_) => Job::FutStartRejecting,
            None => Job::FutStart,
        };
        self.sched_job(start, vec![v, drop], None);
    }

    /// Box the race future `v` (an owned temporary of promise type `t`) in the wrapper.
    fn box_race(&mut self, v: Operand, t: TyId) -> Operand {
        let inner = self.take_owned(v);
        let d = self.box_race_future(inner, t);
        self.owned_result(Some(d), t)
    }

    /// The race future `inner` (taken: this owns it) boxed in the wrapper, in a new temporary.
    pub(super) fn box_race_future(&mut self, inner: Operand, t: TyId) -> crate::vir::Local {
        let slot = self.cx.promise_slot(t);
        let (wa, fi) = self.cx.race_box_agg(slot);
        let w = self.temp(Ty::Agg(wa));
        self.assign(proj(&Place::local(w), Proj::Field(fi)), Rvalue::Use(inner));
        let (size, align) = self.cx.size_align(Ty::Agg(wa));
        let poll = cfunc(self.cx.func(Work::RaceBoxPoll(slot)));
        let drop = cfunc(self.cx.func(Work::RaceBoxDrop(slot)));
        let wp = self.addr(Place::local(w));
        let args = vec![
            poll,
            drop,
            wp,
            cint(size as i128, Ty::U64),
            cint(align as i128, Ty::U64),
        ];
        let d = self.temp(Ty::Ptr);
        self.sched_job(Job::FutBox, args, Some(Place::local(d)));
        d
    }

    /// `(state, cx) -> u32` of the race wrapper (see module docs).
    pub(in crate::lower) fn build_race_box_poll(cx: &'c mut Cx<'h>, slot: TyId) -> Function {
        let (wa, fi) = cx.race_box_agg(slot);
        let st_ty = cx.ty(slot);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let cxl = lw.new_local(Ty::Ptr, Some("cx".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(wa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(fi)));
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
        if fi != 0 {
            let from = lw.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, inner.clone(), cint(16, Ty::U64)),
            );
            let from = lw.operand_place(from, Ty::Ptr);
            let result = Operand::Copy(proj(&from, Proj::Deref(st_ty)));
            lw.assign(proj(&base, Proj::Field(0)), Rvalue::Use(result));
        }
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(cint(1, Ty::U32)));
        let sym = format!("_Grace_box_poll_{}", lw.cx.type_symbol(slot));
        lw.finish(sym, vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// `(state)` of the race wrapper, unfinished: drop the race (started losers run on).
    pub(in crate::lower) fn build_race_box_drop(cx: &'c mut Cx<'h>, slot: TyId) -> Function {
        let (wa, fi) = cx.race_box_agg(slot);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(wa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(fi)));
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("_Grace_box_drop_{}", lw.cx.type_symbol(slot));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }
}
