//! An inline `Promise.all` (all.rs) while a later element awaits: the children started so far run
//! on at each resume, and one that ends with an error, which a later element's throw may leave
//! too, is a promise nothing handles yet, as in Node (#4224).

use velt_sema::hir::{self, TyId};

use super::all::Child;
use crate::lower::cleanup::Awaited;
use crate::lower::flags::FlagScan;
use crate::lower::job::Job;
use crate::lower::{cfunc, cint, FnLower, Work};
use crate::vir::{self, Local, Operand, Place, Rvalue, Ty};

/// What an element's promise is.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Elem {
    /// An async function's call's, widened or not: this join's alone, lazy until it is polled.
    Fresh,
    /// Another call's, lazy until it is polled or running already, and others may hold it.
    Call,
    /// One that runs already: read from a place, a task's handle, or what a function that isn't
    /// async returns.
    Held,
    /// `Promise.race` or `any` of an array: the runtime's future, not a promise it can start.
    Race,
    /// Another builtin's (`sleep`), with no rejection of its own.
    Builtin,
}

/// What a poll does with a child it ends with an `Err` (a `Result` slot of type `rv`).
#[derive(Clone)]
pub(super) struct OnErr {
    pub(super) rv: Ty,
    /// Where to keep the location of its throw.
    pub(super) loc: Option<Local>,
    /// The array isn't built yet, so nothing handles the rejection: the promise type, and the
    /// flag set once the child is a started promise that rejected (`reject_early`).
    pub(super) early: Option<(TyId, Local)>,
}

/// The children an inline `Promise.all` has started while its later elements, some of which
/// await, are evaluated: each with its done flag.
#[derive(Clone, Default)]
pub(in crate::lower) struct Started(pub(super) Vec<(Child, Local, Option<OnErr>)>);

impl Started {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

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
        for (c, d, on_err) in started {
            // One that rejected already waits for the join (or for the report).
            let next = self.new_block();
            if let Some((_, turned)) = on_err.as_ref().and_then(|o| o.early) {
                let poll = self.new_block();
                self.branch(Operand::Copy(Place::local(turned)), next, poll);
                self.switch_to(poll);
            }
            self.poll_unless_done(&c, d, &cx, &drop_child, on_err);
            self.goto(next);
            self.switch_to(next);
        }
        self.cancelling = outer;
        let resume = std::mem::replace(&mut self.actx().cases[at].1, first);
        self.goto(resume);
        self.switch_to(saved);
    }

    /// What leaving the scope before every element is evaluated (a later element throws, or
    /// unwinds) does with child `c`, started already: an embedded state is cancelled, or its
    /// result dropped (embedded only when no later element can throw: `throws_after`). A heap
    /// child's result is dropped, or, pending, it keeps running on the task. The array was never
    /// built, so nothing handles its rejection: unlike a rejected join's other children
    /// (`release_sibling`) it is let go of as a promise kept in a variable is, which reports it
    /// (`pty` is its type if it can reject).
    pub(super) fn abandon_child(
        &mut self,
        (c, done): (&Child, Local),
        (elem, slot): (TyId, TyId),
        pty: Option<TyId>,
        kind: Elem,
    ) {
        let Child::Heap(f) = c else {
            return self.cancel_children(std::slice::from_ref(c), &[done], elem, slot);
        };
        let Some(pty) = pty.filter(|_| kind != Elem::Builtin) else {
            return self.release_sibling(c, done, elem, slot);
        };
        let fp = Operand::Copy(Place::local(*f));
        let (fin, pend, next) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(done)), fin, pend);
        self.switch_to(fin);
        self.drop_child_result(c, elem, slot);
        self.fut_drop_call(vec![fp.clone()]);
        self.goto(next);
        self.switch_to(pend);
        let left = match kind {
            Elem::Race => Operand::Copy(Place::local(self.box_race_future(fp, pty))),
            _ => fp,
        };
        if kind != Elem::Held {
            // Lazy, polled once: a started promise of the task from now on.
            let drop = self.unclaimed_drop_fn(pty);
            self.sched_job(Job::FutStartRejecting, vec![left.clone(), drop], None);
        }
        self.fut_drop_call(vec![left]);
        self.goto(next);
        self.switch_to(next);
    }

    /// Is `e` a call of an async function, not widened?
    pub(super) fn is_async_call(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => self.cx.is_async_fn(*d),
            _ => false,
        }
    }

    /// Is `e`, an operand of a literal or a call before later ones (`rest`), a promise converted
    /// to a wider type that can reject, with a later operand that awaits? Its converter's wrapper
    /// stays lazy until the literal or the call takes it, and the promise is nobody's until then,
    /// as in Node (`Promise.race([p, f(await g())])`, #4313): a rejection nobody claims by the
    /// checkpoint is reported. So the wrapper awaits a view of the promise, shared, whose take
    /// claims nothing (async_fn/widen.rs): the promise is reported as any shared one nobody
    /// claimed, and claimed only by whoever takes the wrapper.
    pub(in crate::lower) fn converted_early(&mut self, e: &hir::Expr, rest: &[hir::Expr]) -> bool {
        if self.dead() || self.in_std() || !self.is_widened(e) {
            return false;
        }
        let pty = self.sub(e.ty);
        if self.cx.promise_error(pty).is_none() {
            return false;
        }
        let (hir, locals) = (self.cx.hir, self.info.len());
        rest.iter().any(|r| FlagScan::suspends(hir, r, locals).0)
    }

    /// `lower` run with the next promise conversion awaiting a view (`view_widen`) when `on`.
    pub(in crate::lower) fn view_widened<T>(
        &mut self,
        on: bool,
        lower: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.view_widen = on;
        let v = lower(self);
        self.view_widen = false;
        v
    }

    /// Is `e` a promise converted to a wider type (the wrapper `PromiseWiden` makes)?
    pub(in crate::lower) fn is_widened(&self, e: &hir::Expr) -> bool {
        matches!(
            &e.kind,
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                args,
            } if !args.is_empty()
        )
    }

    /// What element `e`'s promise is ([`Elem`]).
    pub(super) fn elem_kind(&mut self, e: &hir::Expr) -> Elem {
        use hir::Intrinsic as I;
        match &e.kind {
            hir::ExprKind::Call { callee, args } => match callee {
                // The wrapper of a call is a lazy promise of its own.
                hir::Callee::Intrinsic(I::PromiseWiden) if !args.is_empty() => {
                    match self.elem_kind(&args[0]) {
                        Elem::Held => Elem::Held,
                        Elem::Fresh => Elem::Fresh,
                        _ => Elem::Call,
                    }
                }
                hir::Callee::Intrinsic(I::Share | I::Spawn | I::SpawnHandled) => Elem::Held,
                hir::Callee::Intrinsic(I::PromiseAll) => Elem::Call,
                hir::Callee::Intrinsic(I::PromiseRace | I::PromiseAny) => Elem::Race,
                hir::Callee::Intrinsic(_) => Elem::Builtin,
                _ if self.is_async_call(e) => Elem::Fresh,
                // A function that isn't async started the promise it returns, or got it, unless
                // it returns a call's promise unstarted (lazy_return.rs).
                hir::Callee::Def(d, _)
                    if !self.cx.is_async_fn(*d)
                        && !self.cx.is_async_host(*d)
                        && !self.cx.returns_lazy(*d) =>
                {
                    Elem::Held
                }
                _ => Elem::Call,
            },
            _ => Elem::Held,
        }
    }

    /// Heap child `f` just ended with an `Err` (in its slot, of type `rv`) before the array is
    /// built: it becomes a started promise of type `pty` that rejected with it, which the runtime
    /// watches as any stored one: reported at the next microtask checkpoint unless the join has
    /// taken it by then. `turned` says so; its `done` flag is clear again.
    pub(super) fn reject_early(
        &mut self,
        f: Local,
        rv: Ty,
        done: Local,
        (pty, turned): (TyId, Local),
    ) {
        let res = self.child_result(&Child::Heap(f), rv);
        let own = self.copy_to_temp(Operand::Copy(res), rv);
        self.fut_drop_call(vec![Operand::Copy(Place::local(f))]);
        let (size, align) = self.cx.size_align(rv);
        let poll = cfunc(self.cx.func(Work::SettledPoll));
        let drop = self.unclaimed_drop_fn(pty);
        let a = self.addr(Place::local(own));
        let args = vec![
            poll,
            drop.clone(),
            a,
            cint(size as i128, Ty::U64),
            cint(align as i128, Ty::U64),
        ];
        self.sched_job(Job::FutBox, args, Some(Place::local(f)));
        self.assign(Place::local(done), Rvalue::Use(Self::cbool(false)));
        self.assign(Place::local(turned), Rvalue::Use(Self::cbool(true)));
        let fp = Operand::Copy(Place::local(f));
        self.sched_job(Job::FutStartRejecting, vec![fp, drop], None);
    }

    /// `(state, cx) -> u32` of a boxed promise made settled: READY, the result is in place.
    pub(in crate::lower) fn build_settled_poll(cx: &mut crate::lower::Cx<'_>) -> vir::Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.new_local(Ty::Ptr, Some("state".into()));
        lw.new_local(Ty::Ptr, Some("cx".into()));
        lw.terminate(vir::Terminator::Return(cint(1, Ty::U32)));
        lw.finish("_Gsettled_poll".into(), vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// What a poll does when it ends a child with an `Err`, if there is anything to do.
    pub(super) fn on_err(
        &mut self,
        loc: Option<Local>,
        elem: TyId,
        err: Option<TyId>,
        early: Option<(TyId, Local)>,
    ) -> Option<OnErr> {
        let rv = self.result_of(elem, err?);
        (loc.is_some() || early.is_some()).then_some(OnErr { rv, loc, early })
    }
}
