//! `await Promise.all([a, b, …])` of an array literal, compiled inline in the poll function
//! (rt_abi_async.md §1): no `velt_rt_all`, and no boxing of direct calls.
//!
//! - The elements are evaluated in order, and each child runs its first poll right after its
//!   own element, before the next element is evaluated: Node runs an async call's synchronous
//!   part at the call (#4135). When a later element awaits, the resume of that `await` first
//!   polls the children started so far (#4224). Not in a literal with a `yield` in an element
//!   after the first: there the children are made at their elements and have their first polls
//!   at the join's resume. When the promises cannot reject and no later element can throw,
//!   a direct call of a compiled async function becomes a child state embedded in this state;
//!   any other promise is taken as a heap future. When they can reject, or a later element can
//!   throw, every child is a heap future: on an early rejection or a throw the others must keep
//!   running (JS), which an embedded state can't. Until the last element is evaluated, the
//!   scope owns the children started so far.
//!   A promise that is not a call's (read from a variable or a field) runs already: its first
//!   poll comes after the last element, since a later element may still share it. So does a
//!   call's that can reject when a later element awaits: it is started as a stored one, whose
//!   rejection is reported when nothing has handled it by the next microtask checkpoint.
//! - The elements' evaluation, the children's first runs among it, is a synchronous run under
//!   way, as a started promise's first run is: when a child is a call of the program's async
//!   function, the task's await word is raised once around it (rt_abi_async.md "Awaiting"), so
//!   a child's `await` of a settled value takes its step and the later elements run before it
//!   goes on (#4159, #3689). The scope lowers it again on every way out (a later element's
//!   throw, an unwind). Leaves (`sleep(0)`), promises made before and std's async functions run
//!   no `await` of the program's in their first polls: no raise for them. It is raised right
//!   before a child's first poll and lowered before an element that awaits and after the last:
//!   the raise ends inside the poll that made it. On Windows x64 calls get no cleanup pads: a panic in a child's first run that a `catchPanic` further up the task catches
//!   leaves the word raised on that task, which costs steps but keeps Node's order.
//! - The join decides right after the elements, from the children's done flags: a child woken
//!   by a later element has woken the task, which polls it at the resume, so none is polled
//!   twice in a row.
//! - One suspension: its resume block polls every child whose `done` flag is still clear (a
//!   child is never polled after READY) and suspends while any is pending. The children are
//!   polled with a copy of the poll's `cx` (the same two words at another address), so a child's
//!   `await yieldNow()` is not its task root's own: the root's own yield takes one test, and the
//!   children's, which may come several in a poll, take their turns in order (rt_abi_async.md
//!   `velt_rt_yield_now`, #3687).
//! - Promises that can reject: the first pass runs every child up to its first suspension (the
//!   calls of the literal, in JS), then the first `Err` in array order rejects the join. After
//!   that, a child that finishes with an `Err` rejects right after its poll, before the rest of
//!   the pass polls its siblings (in JS the rejection handler runs before the next woken
//!   promise). The other finished results are dropped, and the pending children are handed to
//!   the task (`velt_rt_fut_detach`), handled, so they run to completion quietly after the
//!   handler (rt_abi_async.md §1.1).
//! - Once all are done, the results move into a fresh `T[]` (heap futures are freed).
//! - Its cancel block drops the pending children, the results of the finished ones, and
//!   everything the scopes own.

use velt_sema::hir::{self, DefId, PassMode, TyId};

use std::rc::Rc;

use super::AsyncInfo;
use crate::lower::cleanup::Awaited;
use crate::lower::flags::FlagScan;
use crate::lower::operand::proj;
use crate::lower::rt::Rt;
use crate::lower::{cint, unit, FnLower, Work};
use crate::vir::{self, BinOp, Const, Local, Operand, Place, Proj, Rvalue, Ty};

/// One child of an inline `Promise.all`.
#[derive(Clone)]
enum Child {
    /// Embedded state of a compiled async call (its `$poll`/`$drop`).
    State {
        def: DefId,
        targs: Vec<TyId>,
        info: AsyncInfo,
        local: Local,
    },
    /// Owned heap future (`VeltFut*`).
    Heap(Local),
}

/// The children an inline `Promise.all` has started while its later elements, some of which
/// await, are evaluated: each with its done flag and where its throw's location goes.
#[derive(Clone, Default)]
pub(in crate::lower) struct Started(Vec<(Child, Local, Option<(Local, Ty)>)>);

impl FnLower<'_, '_> {
    /// Suspension `k`, if it is inside an element of an inline `Promise.all` (`joins`): its
    /// resume first polls the children started so far, as Node runs them on while the function
    /// awaits, each in its turn (a child's step waits for its own ticket). `drop_child` drops
    /// what the suspension waits for, for the pads of these polls, which cancel the children.
    pub(super) fn poll_started_first(&mut self, k: i128, drop_child: Awaited) {
        let started: Vec<_> = (self.joins.iter().flat_map(|j| j.0.clone()))
            .filter(|c| self.owes_run(c.1))
            .collect();
        if started.is_empty() {
            return;
        }
        let Some(at) = self.actx().cases.iter().position(|c| c.0 == k) else {
            return;
        };
        let saved = self.cur;
        let first = self.new_block();
        self.live[first.0 as usize] = true;
        self.switch_to(first);
        let outer = std::mem::replace(&mut self.cancelling, true);
        let cx = self.child_cx();
        for (c, d, save) in started {
            self.poll_unless_done(&c, d, &cx, &drop_child, save);
        }
        self.cancelling = outer;
        let resume = std::mem::replace(&mut self.actx().cases[at].1, first);
        self.goto(resume);
        self.switch_to(saved);
    }

    /// `await Promise.all(elems)`; `pty` is the joined promise type `Promise<T[], E>`.
    pub(super) fn await_all_inline(&mut self, elems: &[hir::Expr], pty: TyId) -> Operand {
        let arr_ty = self.cx.promise_result(pty);
        let err = self.cx.promise_error(pty);
        let elem = self.elem_ty(arr_ty);
        // What a heap child leaves in its slot: `Result<T, E>` when it can reject.
        let slot = match err {
            Some(e) => self.cx.intern(velt_sema::hir::TyKind::Result(elem, e)),
            None => elem,
        };
        // Each child starts as soon as its element is evaluated, before the next one: Node runs
        // an async call's synchronous part at the call (#4135). Until every element is
        // evaluated, the scope owns the children started so far: a later element that throws
        // leaves them running, handled, as Node does, which an embedded state cannot (it lives
        // in this frame). So a call is embedded only when no later element can throw.
        let throws_after = self.throws_after(elems);
        // Not when an element after the first holds a `yield`: the children started before would
        // wait while the generator is not asked for its next value, where Node runs them on. Such
        // a literal makes its children at their elements and gives them their first polls at the
        // resume, embedded whenever the join cannot reject, and raises no word. An `await` there
        // is no such wait: its resume polls the children started so far (`poll_started_first`,
        // #4224). The first element's own `await` or `yield` comes before any child is made.
        let locals = self.info.len();
        let hir = self.cx.hir;
        let suspends: Vec<(bool, bool)> = (elems.iter())
            .map(|e| FlagScan::suspends(hir, e, locals))
            .collect();
        let later_yields = suspends.iter().skip(1).any(|s| s.1);
        let later_awaits = suspends.iter().skip(1).any(|s| s.0);
        let start = !later_yields;
        if start && later_awaits && !self.in_std() {
            self.cx
                .sched_observers
                .insert(super::await_order::INLINE_ALL_AWAITS);
        }
        let mut children: Vec<Child> = vec![];
        let mut done: Vec<Local> = vec![];
        // Where each heap child that can reject threw, saved right after the poll that ended it:
        // a rejection reports its own throw, not the `await` (Node's stack points there), even
        // when a later child threw meanwhile.
        let mut locs: Vec<Option<Local>> = vec![];
        // The children whose first poll comes after the last element: a promise that is not a
        // call's (read from a variable or a field) runs already, so it has nothing to start, and
        // a poll would adopt it (sched_node.velt `pollNode`) while a later element can still
        // share it: its holders only wait for it, so nobody would drive it any more.
        let mut waits: Vec<bool> = vec![];
        // The elements' evaluation from the first child's first poll on is a synchronous run
        // under way, as a started promise's first run is: a child's `await` of a settled value
        // yields, so the later elements run before it goes on, as in Node (rt_abi_async.md
        // "Awaiting"). Raised right before that poll and lowered before an element with an
        // `await` and after the last one (then raised again before the next child's), so nothing
        // suspends in between and the raise ends inside the poll that made it; lowered too on
        // every way out (a later element's throw, a panic the task catches), as std's `firstRun`
        // catches inside. Only a call the child
        // runs from its start has such an `await`: a leaf (`sleep(0)`) or a promise made before
        // has run what it runs at its making, and std code takes no steps.
        let word = self.temp(Ty::Bool);
        let raise = start && elems.iter().any(|e| self.first_run_is_a_call(e));
        let mut raised = false;
        self.joins.push(Started::default());
        for (i, (e, later_throws)) in elems.iter().zip(throws_after).enumerate() {
            // No raise lasts over an `await`: it would outlive the poll that made it.
            if raised && suspends[i].0 {
                self.take_run(word);
                self.raise_await_word(false);
                raised = false;
            }
            let embed = err.is_none() && (!start || !later_throws);
            // A call that can reject before the array is built (a later element awaits) is
            // started as a stored promise is, in Node's sense: nothing handles its rejection
            // until the join takes it, so one that comes before is reported (exit code 1).
            let call = matches!(e.kind, hir::ExprKind::Call { .. });
            let started = start && call && err.is_some() && suspends[i + 1..].iter().any(|s| s.0);
            let c = self.all_child(e, embed, started);
            if self.dead() {
                break;
            }
            let call = call && !started;
            let d = self.temp(Ty::Bool);
            self.assign(Place::local(d), Rvalue::Use(Self::cbool(false)));
            let loc = match (&c, err, self.cx.locs.is_some()) {
                (Child::Heap(_), Some(_), true) => {
                    let l = self.temp(Ty::Ptr);
                    self.assign(Place::local(l), Rvalue::Use(cint(0, Ty::Ptr)));
                    Some(l)
                }
                _ => None,
            };
            if raise && call && !raised && self.raise_await_word(true) {
                raised = true;
                let lower: Awaited = Rc::new(|lw| {
                    lw.raise_await_word(false);
                });
                self.own_run(word, lower.clone(), lower);
            }
            if start && call {
                let cx = self.child_cx();
                // Its first poll; a pad of it drops this child alone, those before (and the
                // word's raise) are the scope's.
                let (one, od) = (c.clone(), d);
                let own: Awaited = Rc::new(move |lw| {
                    lw.cancel_children(std::slice::from_ref(&one), &[od], elem, slot)
                });
                let save = loc.zip(err).map(|(l, e)| (l, self.result_of(elem, e)));
                self.poll_unless_done(&c, d, &cx, &own, save);
            }
            let (one, od) = (c.clone(), d);
            let abandon: Awaited = Rc::new(move |lw| lw.abandon_child(&one, od, elem, slot));
            let (one, od) = (c.clone(), d);
            let cancel: Awaited = Rc::new(move |lw| {
                lw.cancel_children(std::slice::from_ref(&one), &[od], elem, slot)
            });
            let left = if started { cancel.clone() } else { abandon };
            self.own_run(d, left, cancel);
            if start && call && suspends[i + 1..].iter().any(|s| s.0) {
                let save = loc.zip(err).map(|(l, e)| (l, self.result_of(elem, e)));
                if let Some(j) = self.joins.last_mut() {
                    j.0.push((c.clone(), d, save));
                }
            }
            children.push(c);
            done.push(d);
            locs.push(loc);
            waits.push(start && !call);
        }
        self.joins.pop();
        for &d in &done {
            self.take_run(d);
        }
        if raised {
            self.take_run(word);
            self.raise_await_word(false);
        }
        if self.dead() {
            return unit();
        }
        // Set during the first pass, which runs every child up to its first suspension (the
        // calls of the array literal, in JS) before a rejection is taken.
        let first = err.map(|_| {
            let f = self.temp(Ty::Bool);
            self.assign(Place::local(f), Rvalue::Use(Self::cbool(true)));
            f
        });
        // What a pad of a child's poll drops: what the cancel block does.
        let (cs, ds) = (children.clone(), done.clone());
        let drop_children: Awaited = Rc::new(move |lw| lw.cancel_children(&cs, &ds, elem, slot));
        for (i, _) in waits.iter().enumerate().filter(|w| *w.1) {
            let cx = self.child_cx();
            let save = locs[i].zip(err).map(|(l, e)| (l, self.result_of(elem, e)));
            self.poll_unless_done(&children[i], done[i], &cx, &drop_children, save);
        }
        let (k, resume) = self.suspension();
        // Every child had its first poll at its element: whether all are done is in their
        // flags, and one woken since (by a later element) has woken the task, which polls it at
        // the resume. So no pass now: it would poll each pending child twice in a row.
        // Unstarted children (`start` off) have their first polls there.
        let all = self.temp(Ty::Bool);
        let decide = self.new_block();
        if start {
            let mut entry_done = Self::cbool(true);
            for &d in &done {
                let both =
                    Rvalue::Binary(BinOp::BitAnd, entry_done, Operand::Copy(Place::local(d)));
                entry_done = self.rvalue_temp(Ty::Bool, both);
            }
            self.assign(Place::local(all), Rvalue::Use(entry_done));
            self.goto(decide);
        } else {
            self.goto(resume);
        }
        self.switch_to(resume);
        let child_cx = self.child_cx();
        let mut all_done = Self::cbool(true);
        for (i, (c, &d)) in children.iter().zip(&done).enumerate() {
            let save = locs[i].zip(err).map(|(l, e)| (l, self.result_of(elem, e)));
            self.poll_unless_done(c, d, &child_cx, &drop_children, save);
            if let (Some(e), Some(f)) = (err, first) {
                let (check, next) = (self.new_block(), self.new_block());
                self.branch(Operand::Copy(Place::local(f)), next, check);
                self.switch_to(check);
                self.reject_if_err(i, &children, &done, elem, e, locs[i]);
                self.goto(next);
                self.switch_to(next);
            }
            let both = Rvalue::Binary(BinOp::BitAnd, all_done, Operand::Copy(Place::local(d)));
            all_done = self.rvalue_temp(Ty::Bool, both);
        }
        self.assign(Place::local(all), Rvalue::Use(all_done));
        self.goto(decide);
        self.switch_to(decide);
        if let (Some(e), Some(f)) = (err, first) {
            let (check, next) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(f)), check, next);
            self.switch_to(check);
            self.assign(Place::local(f), Rvalue::Use(Self::cbool(false)));
            for (i, &loc) in locs.iter().enumerate() {
                self.reject_if_err(i, &children, &done, elem, e, loc);
            }
            self.goto(next);
            self.switch_to(next);
        }
        let ready = self.rvalue_temp(
            Ty::U32,
            Rvalue::Cast(Operand::Copy(Place::local(all)), Ty::U32),
        );
        let (cs, ds) = (children.clone(), done.clone());
        self.after_poll(k, ready, move |lw| lw.cancel_children(&cs, &ds, elem, slot));
        // Settled: Node settles the joined promise in the reaction it queued on the deciding
        // input, a microtask of its own, and the code after the `await` takes its step after
        // that one (suspend.rs `await_step`), so two steps.
        for _ in 0..2 {
            let (cs, ds) = (children.clone(), done.clone());
            self.await_step(move |lw| lw.cancel_children(&cs, &ds, elem, slot));
        }
        self.collect_results(&children, arr_ty, elem, err)
    }

    /// If child `i` finished with an `Err`, reject now (see the module docs). Continues where it
    /// didn't.
    fn reject_if_err(
        &mut self,
        i: usize,
        children: &[Child],
        done: &[Local],
        elem: TyId,
        err: TyId,
        loc: Option<Local>,
    ) {
        let c = &children[i];
        let Child::Heap(f) = c else { return };
        let rty = self.cx.intern(velt_sema::hir::TyKind::Result(elem, err));
        let rv = self.cx.ty(rty);
        let (check, next, err_bb) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(done[i])), check, next);
        self.switch_to(check);
        let res = self.child_result(c, rv);
        let tag = Operand::Copy(proj(&res, Proj::Field(0)));
        let is_err = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
        self.branch(is_err, err_bb, next);
        self.switch_to(err_bb);
        let own = self.copy_to_temp(Operand::Copy(res), rv);
        // Where the child threw it (its claim made that this thread's), for the raise below.
        let held = self.hold_throw_loc();
        self.fut_drop_call(vec![Operand::Copy(Place::local(*f))]);
        for (j, (other, &od)) in children.iter().zip(done).enumerate() {
            if j != i {
                self.release_sibling(other, od, elem, rty);
            }
        }
        // Rejected: the joined promise rejects in the reaction Node queued on the input, and
        // the handler takes its step after that one and the losers' (suspend.rs `await_step`).
        for _ in 0..2 {
            self.await_step(move |lw| lw.drop_glue(Place::local(own), rty));
        }
        let ev = self.cx.view(rty, 1);
        let e = Operand::Copy(proj(
            &proj(&Place::local(own), Proj::Cast(ev)),
            Proj::Field(1),
        ));
        // The child's own throw, saved right after its poll (a sibling polled after it may
        // have thrown since); else the one held when the rejection was found; else this site's.
        self.raise_held_loc(loc.or(held));
        self.route_error(e, err);
        self.switch_to(next);
    }

    /// A sibling of the rejected child: a finished one's result is dropped; a pending one keeps
    /// running (started on this task if it was lazy) with its outcome handled quietly.
    fn release_sibling(&mut self, c: &Child, done: Local, elem: TyId, rty: TyId) {
        let Child::Heap(f) = c else {
            crate::lower::ice("embedded child of a Promise.all that can reject")
        };
        let fp = Operand::Copy(Place::local(*f));
        let (fin, pend, next) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(done)), fin, pend);
        self.switch_to(fin);
        self.drop_child_result(c, elem, rty);
        self.fut_drop_call(vec![fp.clone()]);
        self.goto(next);
        self.switch_to(pend);
        let quiet = self.result_drop_fn(rty).unwrap_or_else(|| cint(0, Ty::Ptr));
        // A lazy child joins the task's started promises and runs after this continuation; a
        // started one (a stored `p` in the literal) keeps running; both are handled.
        self.call_rt(Rt::FutDetach, vec![fp, quiet], None);
        self.goto(next);
        self.switch_to(next);
    }

    /// Drop the (finished) result of child `c`: an embedded state's `T`, a heap child's slot.
    fn drop_child_result(&mut self, c: &Child, elem: TyId, rty: TyId) {
        let t = match c {
            Child::State { .. } => elem,
            Child::Heap(_) => rty,
        };
        let vt = self.cx.ty(t);
        if vt != Ty::Unit {
            let p = self.child_result(c, vt);
            self.drop_glue(p, t);
        }
    }

    fn cbool(b: bool) -> Operand {
        Operand::Const(Const::Bool(b), Ty::Bool)
    }

    /// Does the first poll of element `e`'s child run the program's code of an async function
    /// from its start: a call of a compiled async function not std's, or of a function value or
    /// a method (an async closure's call is not started either: `take_promise`)? A call of a
    /// function that is not async or of a builtin (`sleep`) returns a promise it made (a leaf,
    /// or one started there), as does every other expression.
    fn first_run_is_a_call(&self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Call { callee, .. } = &e.kind else {
            return false;
        };
        match callee {
            hir::Callee::Def(d, _) => self.cx.is_async_fn(*d) && !self.std_fn(*d),
            hir::Callee::Intrinsic(_) => false,
            _ => true,
        }
    }

    /// Raise (`up`) or lower the task's await word (`*(*cx)`, rt_abi_async.md "Awaiting") around
    /// a child's first run at its element: the run is synchronous, as a started promise's first
    /// run is (std/lang/hooks/sched_node.velt `firstRun`), so an `await` in it takes its step.
    /// Not in std code, which takes no steps. Returns whether code was emitted; raising also
    /// keeps the program's step code (await_order.rs `OBSERVERS`).
    fn raise_await_word(&mut self, up: bool) -> bool {
        if self.dead() || self.in_std() {
            return false;
        }
        self.cx
            .sched_observers
            .insert(super::await_order::INLINE_ALL);
        if self.cx.no_await_steps {
            return false;
        }
        let cx = self.poll_cx();
        let cxp = self.operand_place(cx, Ty::Ptr);
        let wp = self.copy_to_temp(Operand::Copy(proj(&cxp, Proj::Deref(Ty::Ptr))), Ty::Ptr);
        let wpp = self.operand_place(Operand::Copy(Place::local(wp)), Ty::Ptr);
        let w = proj(&wpp, Proj::Deref(Ty::U32));
        let op = if up { BinOp::Add } else { BinOp::Sub };
        let n = self.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(op, Operand::Copy(w.clone()), cint(1, Ty::U32)),
        );
        self.assign(w, Rvalue::Use(n));
        true
    }

    /// Evaluate one element into its child: a direct call of a compiled async function becomes
    /// a state embedded in this one, made from its arguments, if `embed` allows one; anything
    /// else a heap future, `started` (as a call kept as a value is) or not.
    fn all_child(&mut self, e: &hir::Expr, embed: bool, started: bool) -> Child {
        if let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, targs),
            args,
        } = &e.kind
        {
            let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
            let embeddable = embed && self.cx.is_async_fn(*d);
            if let Some(info) = embeddable.then(|| self.cx.async_info(*d, &targs)).flatten() {
                let modes: Vec<PassMode> =
                    self.cx.fn_def(*d).params.iter().map(|p| p.mode).collect();
                let vals = self.async_args(args, &modes);
                let local = self.temp(Ty::Agg(info.state));
                if !self.dead() {
                    self.init_state(&info, &Place::local(local), vals);
                }
                return Child::State {
                    def: *d,
                    targs,
                    info,
                    local,
                };
            }
        }
        let fut = self.take_promise_as(e, !started);
        let l = self.temp(Ty::Ptr);
        if !self.dead() {
            self.assign(Place::local(l), Rvalue::Use(fut));
        }
        Child::Heap(l)
    }

    /// What leaving the scope before every element is evaluated (a later element throws, or
    /// unwinds) does with child `c`, started already: an embedded state is cancelled, or its
    /// result dropped; a heap child's result is dropped, or, pending, it keeps running on the
    /// task, handled, as Node leaves a started call running (embedded only when no later
    /// element can throw: `throws_after`).
    fn abandon_child(&mut self, c: &Child, done: Local, elem: TyId, slot: TyId) {
        match c {
            Child::State { .. } => {
                self.cancel_children(std::slice::from_ref(c), &[done], elem, slot);
            }
            Child::Heap(_) => self.release_sibling(c, done, elem, slot),
        }
    }

    /// For each element, whether one after it may throw while it is evaluated.
    fn throws_after(&mut self, elems: &[hir::Expr]) -> Vec<bool> {
        let mut out = vec![false; elems.len()];
        let mut acc = false;
        for (i, e) in elems.iter().enumerate().rev() {
            out[i] = acc;
            acc = acc || self.may_throw(e);
        }
        out
    }

    /// May evaluating `e` throw (not panic)? Conservative: `false` only for literals, locals,
    /// reads, operators, literals of aggregates, closures, and calls of functions that throw
    /// nothing (checked: a function without `throws` cannot throw) or of async functions, whose
    /// throws reject their promise, with arguments that may not throw either.
    fn may_throw(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Lit(_) | K::Local(..) | K::Global(_) | K::FnRef(..) | K::Closure(_) => false,
            K::Await(p) => {
                let pty = self.sub(p.ty);
                let quiet = matches!(self.cx.kind(pty), hir::TyKind::Promise(..))
                    && self.cx.promise_error(pty).is_none();
                !quiet || self.may_throw(p)
            }
            K::Unary { expr, .. }
            | K::Cast(expr)
            | K::Upcast(expr)
            | K::Downcast(expr)
            | K::WrapSome(expr)
            | K::UnwrapSome(expr, _)
            | K::UnwrapVariant { expr, .. }
            | K::Field { base: expr, .. } => self.may_throw(expr),
            K::Index { base, index, .. } => self.may_throw(base) || self.may_throw(index),
            K::Binary { lhs, rhs, .. } | K::Logical { lhs, rhs, .. } => {
                self.may_throw(lhs) || self.may_throw(rhs)
            }
            K::AdtLit { fields: args, .. }
            | K::Variant { args, .. }
            | K::Tuple(args)
            | K::ArrayLit(args) => args.iter().any(|a| self.may_throw(a)),
            K::Call {
                callee: hir::Callee::Def(d, targs),
                args,
            } => {
                let quiet = match self.cx.hir.def(*d) {
                    hir::Def::Fn(f) if f.is_async => true,
                    hir::Def::Fn(f) => match f.throws {
                        None => true,
                        Some(t) => {
                            let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
                            let t = self.cx.subst(t, &targs);
                            matches!(self.cx.kind(t), hir::TyKind::Never)
                        }
                    },
                    _ => false,
                };
                !quiet || args.iter().any(|a| self.may_throw(a))
            }
            _ => true,
        }
    }

    /// `if (!done) { done = poll(child) != 0 }`.
    /// This poll's `cx` copied (its two words, at another address) for the children: see the
    /// module docs. Copied at each poll, as each poll has its own.
    fn child_cx(&mut self) -> Operand {
        let a = self.cx.cx_agg();
        let cx = self.actx().cx;
        let copy = self.temp(Ty::Agg(a));
        let words = proj(&Place::local(cx), Proj::Deref(Ty::Agg(a)));
        self.assign(Place::local(copy), Rvalue::Use(Operand::Copy(words)));
        self.addr(Place::local(copy))
    }

    /// `save`: where to keep the location of the child's throw when this poll ends it with an
    /// `Err` (its result type).
    fn poll_unless_done(
        &mut self,
        c: &Child,
        done: Local,
        cx: &Operand,
        drop_children: &Awaited,
        save: Option<(Local, Ty)>,
    ) {
        let (poll_bb, next) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(done)), next, poll_bb);
        self.switch_to(poll_bb);
        let r = self.temp(Ty::U32);
        let cx = cx.clone();
        self.awaiting(drop_children.clone(), |lw| match c {
            Child::State { info, local, .. } => {
                let sp = lw.addr(Place::local(*local));
                let callee = vir::Callee::Func(info.poll);
                lw.call(callee, vec![sp, cx], Some(Place::local(r)), false);
            }
            Child::Heap(f) => {
                let fp = Operand::Copy(Place::local(*f));
                lw.fut_poll_call(vec![fp, cx], Place::local(r));
            }
        });
        let ready = Rvalue::Binary(BinOp::Ne, Operand::Copy(Place::local(r)), cint(0, Ty::U32));
        self.assign(Place::local(done), ready);
        if let Some((loc, rv)) = save {
            let (check, save_bb) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(done)), check, next);
            self.switch_to(check);
            let res = self.child_result(c, rv);
            let tag = Operand::Copy(proj(&res, Proj::Field(0)));
            let is_err =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
            self.branch(is_err, save_bb, next);
            self.switch_to(save_bb);
            self.call_rt(Rt::ThrowLoc, vec![], Some(Place::local(loc)));
        }
        self.goto(next);
        self.switch_to(next);
    }

    /// The VIR type of a child's `Result<elem, err>` slot.
    fn result_of(&mut self, elem: TyId, err: TyId) -> Ty {
        let rty = self.cx.intern(velt_sema::hir::TyKind::Result(elem, err));
        self.cx.ty(rty)
    }

    /// Where child `c`'s result lives once it is done (state offset 0, or heap future `+16`).
    fn child_result(&mut self, c: &Child, vt: Ty) -> Place {
        let ptr = match c {
            Child::State { local, .. } => self.addr(Place::local(*local)),
            Child::Heap(f) => self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(
                    BinOp::PtrAdd,
                    Operand::Copy(Place::local(*f)),
                    cint(16, Ty::U64),
                ),
            ),
        };
        let base = self.operand_place(ptr, Ty::Ptr);
        proj(&base, Proj::Deref(vt))
    }

    /// Cancel block body: drop pending children and the results of finished ones (`slot`: the
    /// result type a heap child leaves).
    fn cancel_children(&mut self, children: &[Child], done: &[Local], elem: TyId, slot: TyId) {
        for (c, &d) in children.iter().zip(done) {
            let (fin, pend, next) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(d)), fin, pend);
            self.switch_to(fin);
            let t = match c {
                Child::State { .. } => elem,
                Child::Heap(_) => slot,
            };
            let vt = self.cx.ty(t);
            if vt != Ty::Unit {
                let p = self.child_result(c, vt);
                self.drop_glue(p, t);
            }
            if let Child::Heap(f) = c {
                self.fut_drop_call(vec![Operand::Copy(Place::local(*f))]);
            }
            self.goto(next);
            self.switch_to(pend);
            match c {
                Child::State {
                    def, targs, local, ..
                } => {
                    let drop_fn = self.cx.func(Work::AsyncDrop(*def, targs.clone()));
                    let sp = self.addr(Place::local(*local));
                    self.call(vir::Callee::Func(drop_fn), vec![sp], None, false);
                }
                Child::Heap(f) => {
                    self.fut_drop_call(vec![Operand::Copy(Place::local(*f))]);
                }
            }
            self.goto(next);
            self.switch_to(next);
        }
    }

    /// All children are done: move the results into a fresh `T[]` (an owned temporary).
    /// (`err`: heap children hold a `Result<T, err>` whose `Ok` payload moves.)
    fn collect_results(
        &mut self,
        children: &[Child],
        arr_ty: TyId,
        elem: TyId,
        err: Option<TyId>,
    ) -> Operand {
        let n = cint(children.len() as i128, Ty::U64);
        let arr = self.inline_array_with_len(n, elem);
        let ap = Place::local(arr);
        let vt = self.cx.ty(elem);
        for (i, c) in children.iter().enumerate() {
            if vt != Ty::Unit {
                let src = match (c, err) {
                    (Child::Heap(_), Some(e)) => {
                        let rty = self.cx.intern(velt_sema::hir::TyKind::Result(elem, e));
                        let rv = self.cx.ty(rty);
                        let ov = self.cx.view(rty, 0);
                        proj(
                            &proj(&self.child_result(c, rv), Proj::Cast(ov)),
                            Proj::Field(1),
                        )
                    }
                    _ => self.child_result(c, vt),
                };
                let dst = self.elem_place(&ap, cint(i as i128, Ty::U64), elem);
                self.assign(dst, Rvalue::Use(Operand::Copy(src)));
            }
            if let Child::Heap(f) = c {
                self.fut_drop_call(vec![Operand::Copy(Place::local(*f))]);
            }
        }
        self.own_array(arr, arr_ty)
    }
}
