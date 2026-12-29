//! A child of an inline `Promise.all` (`all.rs`): the `cx` its polls get, its poll at the join
//! (call-site hinted for inlining, #4304), where its result lives, and its cancellation.

use velt_sema::hir::{self, DefId, TyId};

use super::all::Child;
use super::all_early::OnErr;
use crate::lower::cleanup::Awaited;
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower, Work};
use crate::vir::{self, BinOp, Local, Operand, Place, Proj, Rvalue, Ty};

/// Where the reactions of an inline `Promise.all`'s children that settled before the last are
/// queued in Node (`at`, 0: none), and how many had settled when it was kept.
pub(super) struct SettleMark {
    pub(super) at: Local,
    seen: Local,
}

impl FnLower<'_, '_> {
    /// This poll's `cx` copied (its two words, at another address) for the children: see the
    /// module docs. Copied at each poll, as each poll has its own.
    pub(super) fn child_cx(&mut self) -> Operand {
        let a = self.cx.cx_agg();
        let cx = self.actx().cx;
        let copy = self.temp(Ty::Agg(a));
        let words = proj(&Place::local(cx), Proj::Deref(Ty::Agg(a)));
        self.assign(Place::local(copy), Rvalue::Use(Operand::Copy(words)));
        self.addr(Place::local(copy))
    }

    /// `if (!done) { done = poll(child) != 0 }`. `on_err`: what to do when this poll ends the
    /// child with an `Err`.
    pub(super) fn poll_unless_done(
        &mut self,
        c: &Child,
        done: Local,
        cx: &Operand,
        drop_children: &Awaited,
        on_err: Option<OnErr>,
    ) {
        let (poll_bb, next) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(done)), next, poll_bb);
        self.switch_to(poll_bb);
        let r = self.temp(Ty::U32);
        let cx = cx.clone();
        self.awaiting(drop_children.clone(), |lw| match c {
            Child::State { info, local, .. } => {
                let sp = lw.addr(Place::local(*local));
                // The child's poll is called here and at its element: inlined at both, as
                // its one call site was before the element started it (#4304).
                if !lw.inline_calls.contains(&info.poll) {
                    lw.inline_calls.push(info.poll);
                }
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
        if let Some(OnErr { rv, loc, early }) = on_err {
            let (check, save_bb) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(done)), check, next);
            self.switch_to(check);
            let res = self.child_result(c, rv);
            let tag = Operand::Copy(proj(&res, Proj::Field(0)));
            let is_err =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
            self.branch(is_err, save_bb, next);
            self.switch_to(save_bb);
            if let Some(loc) = loc {
                let at = self.thrown_at();
                self.assign(
                    Place::local(loc),
                    Rvalue::Use(Operand::Copy(Place::local(at))),
                );
            }
            if let (Some(early), Child::Heap(f)) = (early, c) {
                self.reject_early(*f, rv, done, early);
            }
        }
        self.goto(next);
        self.switch_to(next);
    }

    /// The mark of an inline `Promise.all` of `elems`, made before its suspension; `None` where one
    /// is not needed: a single child, no `await` steps, or calls of async functions alone, which
    /// settle in a step of their own (none in an entry that is its reaction, a credit).
    pub(super) fn settle_mark(&mut self, elems: &[hir::Expr]) -> Option<SettleMark> {
        if self.dead() || self.cx.takes_no_steps() || !self.takes_steps() {
            return None;
        }
        if elems.len() < 2 || elems.iter().all(|e| self.settles_in_own_step(e)) {
            return None;
        }
        let (at, seen) = (self.temp(Ty::U64), self.temp(Ty::U32));
        self.assign(Place::local(at), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U32)));
        Some(SettleMark { at, seen })
    }

    /// Is `e` a call of an async function of the program's, or of an async closure written or bound
    /// here? A call of another function value may return any promise.
    fn settles_in_own_step(&mut self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Call { callee, .. } = &e.kind else {
            return false;
        };
        let d = match callee {
            hir::Callee::Def(d, _) => Some(*d),
            hir::Callee::Indirect(f) => match f.kind {
                hir::ExprKind::Closure(d) => Some(d),
                hir::ExprKind::Local(l, _) => self.let_closure(l),
                _ => None,
            },
            _ => None,
        };
        d.is_some_and(|d| self.cx.is_async_fn(d) && !self.std_fn(d))
    }

    /// After a pass over the children: when more of them are `done` than before and not `all`,
    /// where Node queues the reaction of the one that settled now is kept
    /// (std/lang/hooks/sched.velt `schedAllTick`). The last one's entry may come before it.
    pub(super) fn keep_mark(&mut self, m: &SettleMark, done: &[Local], all: Local) {
        let (some, count) = (self.new_block(), self.new_block());
        let (more, next) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(all)), next, some);
        self.switch_to(some);
        // With nothing else queued, whatever runs next comes after that reaction.
        let cx = self.poll_cx();
        let busy = self.others_queued(&cx);
        self.branch(busy, count, next);
        self.switch_to(count);
        let mut n = cint(0, Ty::U32);
        for &d in done {
            let one = Rvalue::Cast(Operand::Copy(Place::local(d)), Ty::U32);
            let one = self.rvalue_temp(Ty::U32, one);
            n = self.rvalue_temp(Ty::U32, Rvalue::Binary(BinOp::Add, n, one));
        }
        let seen = Operand::Copy(Place::local(m.seen));
        let changed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n.clone(), seen));
        self.branch(changed, more, next);
        self.switch_to(more);
        self.assign(Place::local(m.seen), Rvalue::Use(n));
        let at = Operand::Copy(Place::local(m.at));
        let args = vec![cx, at, Self::cbool(false)];
        self.sched_job(Job::AllTick, args, Some(Place::local(m.at)));
        self.goto(next);
        self.switch_to(next);
    }

    /// The VIR type of a child's `Result<elem, err>` slot.
    pub(super) fn result_of(&mut self, elem: TyId, err: TyId) -> Ty {
        let rty = self.cx.intern(hir::TyKind::Result(elem, err));
        self.cx.ty(rty)
    }

    /// Where child `c`'s result lives once it is done (state offset 0, or heap future `+16`).
    pub(super) fn child_result(&mut self, c: &Child, vt: Ty) -> Place {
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

    /// Is `e` a direct call of a compiled async function that throws nothing, by its own type or as
    /// can_throw/ finds, where its promise's type has an error all the same (promise_payloads.rs)?
    pub(super) fn calm_call(&mut self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, targs),
            args,
        } = &e.kind
        else {
            return false;
        };
        self.calm_callee(*d, targs, args)
    }

    /// [`Self::calm_call`] of `d` with `args`.
    pub(super) fn calm_callee(&mut self, d: DefId, targs: &[TyId], args: &[hir::Expr]) -> bool {
        if !self.cx.is_async_fn(d) || self.proxiable_receiver(d, args) {
            return false;
        }
        let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
        self.calm_fn(d, &targs)
    }

    /// Does the async function `d` throw nothing, where its promise's type has an error?
    pub(super) fn calm_fn(&mut self, d: DefId, targs: &[TyId]) -> bool {
        !self.cx.rejecting.is_empty()
            && self.cx.is_async_fn(d)
            && (self.cx.own_throws(d, targs).is_none() || !self.cx.body_throws(d))
    }

    /// The finished child `c` of a join of [`calm_call`](Self::calm_call)s: one that threw all the
    /// same (a promise it awaits rejected, which its type says nothing of) is uncaught, as the
    /// function's error is where its type has none.
    pub(super) fn calm_child(&mut self, c: &Child, elem: TyId, err: TyId) {
        let rty = self.cx.intern(hir::TyKind::Result(elem, err));
        let rv = self.cx.ty(rty);
        let res = self.child_result(c, rv);
        let tag = Operand::Copy(proj(&res, Proj::Field(0)));
        let is_err = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
        let (threw, next) = (self.new_block(), self.new_block());
        self.branch(is_err, threw, next);
        self.switch_to(threw);
        let ev = self.cx.view(rty, 1);
        let e = Operand::Copy(proj(&proj(&res, Proj::Cast(ev)), Proj::Field(1)));
        self.uncaught_error(e, err);
        if !self.dead() {
            self.terminate(vir::Terminator::Unreachable);
        }
        self.switch_to(next);
    }

    /// Cancel block body: drop pending children and the results of finished ones (`slot`: the
    /// result type a heap child leaves).
    pub(super) fn cancel_children(
        &mut self,
        children: &[Child],
        done: &[Local],
        elem: TyId,
        slot: TyId,
    ) {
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
}
