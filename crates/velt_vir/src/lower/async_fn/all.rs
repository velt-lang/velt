//! `await Promise.all([a, b, …])` of an array literal, compiled inline in the poll function
//! (rt_abi_async.md §1): no `velt_rt_all`, and no boxing of direct calls.
//!
//! - The elements are evaluated in order, and each child runs its first poll right after its
//!   own element, before the next element is evaluated: Node runs an async call's synchronous
//!   part at the call (#4135). When the later elements only make their children (calls of the
//!   program's async functions on literals and unshared variables), no first run can change
//!   what they read: the first polls then run after the last element, in order, in the resume's
//!   code, so each child has one poll here, which LLVM inlines (#4194). Not in a literal with an element after the first that can
//!   suspend the function (an `await` in it): a child started before would wait for this join's
//!   resume while the function awaits there. There the children are made at their elements and have their first
//!   polls at the resume, as before #4135, which starts a call before the `await` later than
//!   Node does (#4224). When the promises cannot reject and no later element can throw,
//!   a direct call of a compiled async function becomes a child state embedded in this state;
//!   any other promise is taken as a heap future. When they can reject, or a later element can
//!   throw, every child is a heap future: on an early rejection or a throw the others must keep
//!   running (JS), which an embedded state can't. Until the last element is evaluated, the
//!   scope owns the children started so far.
//! - The elements' evaluation, the children's first runs among it, is a synchronous run under
//!   way, as a started promise's first run is: when a child is a call of the program's async
//!   function, the task's await word is raised once around it (rt_abi_async.md "Awaiting"), so
//!   a child's `await` of a settled value takes its step and the later elements run before it
//!   goes on (#4159, #3689). The scope lowers it again on every way out (a later element's
//!   throw, an unwind). Leaves (`sleep(0)`), promises made before and std's async functions run
//!   no `await` of the program's in their first polls: no raise for them. It is raised right
//!   before the first child's first poll, after the first element's own `await` if any, and no
//!   later element can suspend: the raise ends inside the poll that made it. On Windows x64 calls get no cleanup
//!   pads: a panic in a child's first run that a `catchPanic` further up the task catches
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

impl FnLower<'_, '_> {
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
        // Not when an element after the first can suspend the function (an `await` in it): a
        // child started before would wait for the join's resume while the function awaits
        // there, where Node runs it on (#4224). Such a literal makes its children at their
        // elements and gives them their first polls at the resume, as before #4135, embedded
        // whenever the join cannot reject, and raises no word. The first element's own `await`
        // comes before any child is made.
        let locals = self.info.len();
        let hir = self.cx.hir;
        let start = !(elems.iter().skip(1)).any(|e| FlagScan::suspends(hir, e, locals));
        // When the later elements only make children (`plain_later`), no first poll can change
        // what they read: the first polls wait for the last element and run, in order, in the
        // resume's code, with the word raised around them. One poll of each child in this
        // function, which keeps a small child's `$poll` inlined in this one (#4194).
        let fused = start && self.plain_later(elems);
        let poll_now = start && !fused;
        let mut children: Vec<Child> = vec![];
        let mut done: Vec<Local> = vec![];
        // The elements' evaluation from the first child's first poll on is a synchronous run
        // under way, as a started promise's first run is: a child's `await` of a settled value
        // yields, so the later elements run before it goes on, as in Node (rt_abi_async.md
        // "Awaiting"). Raised once, right before that poll (after the first element's own
        // `await`, if any: nothing suspends from there to the last element, so the raise ends
        // inside the poll that made it), and lowered on every way out (a later element's throw,
        // a panic the task catches), as std's `firstRun` catches inside. Only a call the child
        // runs from its start has such an `await`: a leaf (`sleep(0)`) or a promise made before
        // has run what it runs at its making, and std code takes no steps.
        let word = self.temp(Ty::Bool);
        let raise = start && elems.iter().any(|e| self.first_run_is_a_call(e));
        let mut raised = false;
        for (e, later_throws) in elems.iter().zip(throws_after) {
            let embed = err.is_none() && (!start || !later_throws);
            let c = self.all_child(e, embed);
            if self.dead() {
                break;
            }
            let d = self.temp(Ty::Bool);
            self.assign(Place::local(d), Rvalue::Use(Self::cbool(false)));
            if raise && poll_now && children.is_empty() && self.raise_await_word(true) {
                raised = true;
                self.own_run(
                    word,
                    Rc::new(|lw| {
                        lw.raise_await_word(false);
                    }),
                );
            }
            if poll_now {
                let cx = self.child_cx();
                // Its first poll; a pad of it drops this child alone, those before (and the
                // word's raise) are the scope's.
                let (one, od) = (c.clone(), d);
                let own: Awaited = Rc::new(move |lw| {
                    lw.cancel_children(std::slice::from_ref(&one), &[od], elem, slot)
                });
                self.poll_unless_done(&c, d, &cx, &own);
            }
            let (one, od) = (c.clone(), d);
            self.own_run(d, Rc::new(move |lw| lw.abandon_child(&one, od, elem, slot)));
            children.push(c);
            done.push(d);
        }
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
        // Fused first polls: the word is raised here, before the resume's code runs them, and
        // lowered after them; `up` tells the resume's pass whether it is the first.
        let up = (fused && raise && self.raise_await_word(true)).then(|| {
            let w = self.temp(Ty::Bool);
            self.assign(Place::local(w), Rvalue::Use(Self::cbool(true)));
            w
        });
        // What a pad of a child's poll drops: what the cancel block does, and the word if raised.
        let (cs, ds) = (children.clone(), done.clone());
        let drop_children: Awaited = Rc::new(move |lw| {
            if let Some(w) = up {
                lw.lower_word_if(w);
            }
            lw.cancel_children(&cs, &ds, elem, slot)
        });
        let (k, resume) = self.suspension();
        // Every child had its first poll at its element: whether all are done is in their
        // flags, and one woken since (by a later element) has woken the task, which polls it at
        // the resume. So no pass now: it would poll each pending child twice in a row.
        // Unstarted children (`start` off, or `fused`) have their first polls there.
        let all = self.temp(Ty::Bool);
        let decide = self.new_block();
        if poll_now {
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
            self.poll_unless_done(c, d, &child_cx, &drop_children);
            if let (Some(e), Some(f)) = (err, first) {
                let (check, next) = (self.new_block(), self.new_block());
                self.branch(Operand::Copy(Place::local(f)), next, check);
                self.switch_to(check);
                self.reject_if_err(i, &children, &done, elem, e);
                self.goto(next);
                self.switch_to(next);
            }
            let both = Rvalue::Binary(BinOp::BitAnd, all_done, Operand::Copy(Place::local(d)));
            all_done = self.rvalue_temp(Ty::Bool, both);
        }
        if let Some(w) = up {
            self.lower_word_if(w);
        }
        self.assign(Place::local(all), Rvalue::Use(all_done));
        self.goto(decide);
        self.switch_to(decide);
        if let (Some(e), Some(f)) = (err, first) {
            let (check, next) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(f)), check, next);
            self.switch_to(check);
            self.assign(Place::local(f), Rvalue::Use(Self::cbool(false)));
            for i in 0..children.len() {
                self.reject_if_err(i, &children, &done, elem, e);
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
        self.fut_drop_call(vec![Operand::Copy(Place::local(*f))]);
        for (j, (other, &od)) in children.iter().zip(done).enumerate() {
            if j != i {
                self.release_sibling(other, od, elem, rty);
            }
        }
        // Rejected: the joined promise rejects in the reaction Node queued on the input, and
        // the handler takes its step after that one and the losers' (suspend.rs `await_step`).
        for _ in 0..2 {
            self.await_step(|lw| lw.drop_glue(Place::local(own), rty));
        }
        let ev = self.cx.view(rty, 1);
        let e = Operand::Copy(proj(
            &proj(&Place::local(own), Proj::Cast(ev)),
            Proj::Field(1),
        ));
        self.record_throw_loc();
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

    /// Do the elements after the first only make their children: each a call of the program's
    /// async function (lazy: its first poll runs it) whose arguments are literals and variables
    /// no closure shares, in a literal where no call passes an argument to change? Then no
    /// child's first run can change what a later element reads, and the first polls can wait
    /// for the last element (`fused`).
    fn plain_later(&self, elems: &[hir::Expr]) -> bool {
        let plain = |a: &hir::Expr| match &a.kind {
            hir::ExprKind::Lit(_) => true,
            hir::ExprKind::Local(l, _) => !self.info[l.0 as usize].in_cell,
            _ => false,
        };
        let mut_arg = |e: &hir::Expr| match &e.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => (self.cx.fn_def(*d).params.iter()).any(|p| p.mode == PassMode::BorrowMut),
            _ => false,
        };
        !elems.iter().any(mut_arg)
            && elems.iter().skip(1).all(|e| match &e.kind {
                hir::ExprKind::Call {
                    callee: hir::Callee::Def(d, _),
                    args,
                } => {
                    self.cx.is_async_fn(*d)
                        && !self.std_fn(*d)
                        && args.len() == self.cx.fn_def(*d).params.len()
                        && args.iter().all(plain)
                }
                _ => false,
            })
    }

    /// Lower the word the fused first polls raised, if `w` says it is still raised (the first
    /// pass), and clear `w`.
    fn lower_word_if(&mut self, w: Local) {
        let (bb, next) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(w)), bb, next);
        self.switch_to(bb);
        self.raise_await_word(false);
        self.assign(Place::local(w), Rvalue::Use(Self::cbool(false)));
        self.goto(next);
        self.switch_to(next);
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
    /// else a heap future.
    fn all_child(&mut self, e: &hir::Expr, embed: bool) -> Child {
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
        let fut = self.take_promise(e);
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

    fn poll_unless_done(&mut self, c: &Child, done: Local, cx: &Operand, drop_children: &Awaited) {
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
        self.goto(next);
        self.switch_to(next);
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
