//! Which task runs a promise that a call gave `spawn` and that may not have started: a synchronous
//! function returns some calls' promises so (lazy_return.rs), and in JS each runs from the call on.
//!
//! - **An async function's call given nothing but plain values** holds nothing of the first task:
//!   the new one runs it from its start, as it does a call written in the `spawn`.
//! - **A call given anything else** (`function go() { return work(c); }`) runs on the task that made
//!   it: its state holds the objects it was given, which that task may hold too, and the changes
//!   it makes to them are the program's, as in Node (#1646). The function that returns it marks it
//!   (std's `schedCallStays`).
//! - **A promise that awaits others the first task runs** (a `Promise.all` the function returned, a
//!   converted promise) is that task's as well, marked where it is made (`schedBox`): its result is
//!   transferred where the promises it awaits finish (#7265).
//!
//! `spawn` can't know which it got from a function: it asks std's `schedPromiseStays`, and starts
//! what stays, as `spawned_value` (kept.rs) does a promise the program kept. [`Cx::lazy_hands`] says
//! which of them a function may return, so that it asks only where there is something to ask.
//!
//! A call written in the `spawn` is the new task's, its arguments transferred as its state is made
//! (ctor.rs `state_from_call`). In the function itself that it calls (`spawn(walk(k))` in `walk`) the
//! state's layout isn't known yet: the call boxes it, and [`Work::AsyncHand`] transfers what is in it.

use velt_sema::hir::{self, DefId, Intrinsic, PassMode, TyId, TyKind};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// In the alignment `schedBox` gets: the promise awaits others that the task making it runs.
pub(super) const STAYS: i128 = 1 << 32;

/// [`Cx::lazy_hands`]: a promise that awaits others, which stays if its result holds anything
/// counted.
const JOIN: u32 = 1;
/// [`Cx::lazy_hands`]: an async function's call given nothing but plain values.
const PLAIN: u32 = 2;
/// [`Cx::lazy_hands`]: a call given anything else, or one nothing is known of.
const CALL: u32 = 4;

impl Cx<'_> {
    /// Which promises the synchronous function `d` may return unstarted: `JOIN`, `PLAIN` and
    /// `CALL`, or 0. Memoized; from the types as declared, the same in every pass.
    pub(in crate::lower) fn lazy_hands(&mut self, d: DefId) -> u32 {
        crate::lower::record::answer("lazy_hands", d, || self.find_lazy_hands(d))
    }

    fn find_lazy_hands(&mut self, d: DefId) -> u32 {
        if let Some(&h) = self.lazy_hands.get(&d) {
            return h;
        }
        let hir = self.hir;
        let hir::Def::Fn(f) = hir.def(d) else {
            return 0;
        };
        if !self.returns_lazy(d) {
            return 0;
        }
        // What it returns by way of itself: anything.
        self.lazy_hands.insert(d, JOIN | CALL);
        let points = self.lazy_return_points(f);
        let found = (points.into_iter()).fold(0, |h, v| h | self.call_hands(v));
        self.lazy_hands.insert(d, found);
        found
    }

    /// [`Self::lazy_hands`] of the promise that the call `p` gives.
    fn call_hands(&mut self, p: &hir::Expr) -> u32 {
        let hir::ExprKind::Call { callee, args } = &p.kind else {
            return 0;
        };
        match callee {
            hir::Callee::Def(d, _) if self.is_async_fn(*d) => match self.takes_plain(*d) {
                true => PLAIN,
                false => CALL,
            },
            hir::Callee::Def(d, _) => self.lazy_hands(*d),
            hir::Callee::Intrinsic(Intrinsic::PromiseWiden | Intrinsic::PromiseSame) => {
                args.last().map_or(0, |p| self.call_hands(p))
            }
            hir::Callee::Intrinsic(Intrinsic::PromiseAll) => JOIN,
            hir::Callee::Intrinsic(_) => 0,
            _ => JOIN | CALL,
        }
    }

    /// Are the parameters and captures of async function `d` numbers, strings and the like?
    fn takes_plain(&mut self, d: DefId) -> bool {
        let f = self.fn_def(d);
        (f.params.iter()).all(|p| {
            let mut t = p.ty;
            while let TyKind::Option(of, _) = self.raw_kind(t) {
                t = *of;
            }
            matches!(
                self.raw_kind(t),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit
            )
        })
    }

    /// Does the call `p` hold anything of the task that makes it? A call's state holds the async
    /// context too, whose count is not atomic (context.rs).
    fn holds_given(&mut self, p: &hir::Expr) -> bool {
        let hands = self.call_hands(p);
        hands & CALL != 0 || hands & PLAIN != 0 && self.context_frame_ty().is_some()
    }

    /// [`Self::holds_given`] of a call of async function `d`.
    fn holds_given_of(&mut self, d: DefId) -> bool {
        !self.takes_plain(d) || self.context_frame_ty().is_some()
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The value `v` of the expression `e`, just returned: where it is the promise of a call left
    /// unstarted (lazy_return.rs), the call is marked as this task's (module docs).
    pub(in crate::lower) fn mark_returned(&mut self, e: &hir::Expr, v: &Operand) {
        if self.dead() || !self.lazy_return(e) {
            return;
        }
        let hir::ExprKind::Call { callee, .. } = &e.kind else {
            return;
        };
        let marked = match callee {
            // The function it calls marked it.
            hir::Callee::Def(d, _) if !self.cx.is_async_fn(*d) => true,
            hir::Callee::Intrinsic(_) => true,
            _ => false,
        };
        if marked || !self.cx.holds_given(e) {
            return;
        }
        let f = self.as_usize(v.clone());
        _ = hooks::sched_call_stays(self, ty::USize::arg(f)).emit(self);
    }

    /// The promise `fut` (type `t`) that the call or closure `p` gave for `spawn`, maybe unstarted:
    /// this task starts it where it stays (module docs).
    pub(super) fn start_staying(&mut self, p: &hir::Expr, fut: &Operand, t: TyId) {
        if self.dead() {
            return;
        }
        if let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, targs),
            ..
        } = &p.kind
        {
            if self.cx.is_async_fn(*d) {
                return self.hand_state(*d, targs, fut);
            }
        }
        let hands = match &p.kind {
            // Its converted promise too, whose wrapper no function starts (widen.rs).
            hir::ExprKind::Closure(d) => self.cx.lazy_hands(*d) | JOIN,
            _ => self.cx.call_hands(p),
        };
        let context = hands & PLAIN != 0 && self.cx.context_frame_ty().is_some();
        if hands & CALL == 0 && !context {
            // Results that hold nothing counted are the new task's own whenever it takes them.
            let slot = self.cx.promise_slot(t);
            if hands & JOIN == 0 || !self.cx.root_holds_counted(slot) {
                return;
            }
        }
        let f = self.as_usize(fut.clone());
        let stays = hooks::sched_stays(self, ty::USize::arg(f)).emit(self).op();
        let (start, on) = (self.new_block(), self.new_block());
        self.branch(stays, start, on);
        self.switch_to(start);
        self.start_kept(fut.clone(), t);
        self.goto(on);
        self.switch_to(on);
    }

    /// Whether the promise `fut` that the call `p` gave unstarted, for a conversion to await, is
    /// one that this task is to run (module docs).
    pub(super) fn call_stays(&mut self, p: &hir::Expr, fut: &Operand) -> Operand {
        let returned = match &p.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => !self.cx.is_async_fn(*d),
            _ => false,
        };
        let stays = self.cx.call_hands(p) & !PLAIN != 0 || self.cx.holds_given(p);
        // Nobody copied what a call that isn't a function's return was given.
        if !returned || !stays {
            return Self::cbool(stays);
        }
        let f = self.as_usize(fut.clone());
        hooks::sched_stays(self, ty::USize::arg(f)).emit(self).op()
    }

    /// The promise `fut` of a call of `def<targs>`, unstarted, goes to a new task with what it was
    /// given (module docs).
    fn hand_state(&mut self, def: DefId, targs: &[TyId], fut: &Operand) {
        if !self.cx.holds_given_of(def) {
            return;
        }
        let targs = targs.iter().map(|&t| self.sub(t)).collect();
        let f = self.cx.func(Work::AsyncHand(def, targs));
        let at = Rvalue::Binary(BinOp::PtrAdd, fut.clone(), cint(16, Ty::U64));
        let state = self.rvalue_temp(Ty::Ptr, at);
        self.call(vir::Callee::Func(f), vec![state], None, false);
    }

    /// `f$hand(state)` ([`Work::AsyncHand`]): the unstarted state at `state` goes to another task:
    /// what it holds is transferred, as one, and its async context is the empty one, as in a state
    /// that a `spawn` makes (ctor.rs `state_from_call`).
    pub(in crate::lower) fn build_async_hand(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let info = cx
            .async_info(def, targs)
            .unwrap_or_else(|| ice("async state layout unavailable"));
        let f = cx.fn_def(def);
        let name = f.name.clone();
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let state = proj(&Place::local(st), Proj::Deref(Ty::Agg(info.state)));
        let mut given = vec![];
        for (p, field) in f.params.iter().zip(&info.inputs) {
            let Some(field) = field else { continue };
            let ty = lw.sub(p.ty);
            let owned = !matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut);
            if owned && lw.cx.root_transfers(ty) {
                given.push((*field, ty));
            }
        }
        lw.xfer_begin();
        for (field, ty) in given {
            let at = proj(&state, Proj::Field(field));
            lw.given_any(ty, |lw| lw.transfer_root_in_place(at, ty));
        }
        lw.xfer_end();
        if let (Some(field), Some(ty)) = (info.ctx, lw.cx.context_frame_ty()) {
            let at = proj(&state, Proj::Field(field));
            lw.drop_glue(at.clone(), ty);
            let fresh = lw.context_capture(ty, true);
            lw.store(at, fresh);
        }
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("{}$hand", lw.cx.instance_symbol(&name, targs));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }
}
