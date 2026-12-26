//! Which task runs a promise that a call gave `spawn` and that may not have started: a synchronous
//! function returns some calls' promises so (lazy_return.rs), and in JS each runs from the call on.
//!
//! - **An async function's call given nothing but plain values**, or literals of them, holds
//!   nothing of the first task: the new one runs it from its start, as it does a call written in
//!   the `spawn`.
//! - **A call given anything else** (`function go() { return work(c); }`) runs on the task that made
//!   it: its state holds the objects it was given, which that task may hold too, and the changes
//!   it makes to them are the program's, as in Node (#1646).
//! - **A promise that awaits others the first task runs** (a `Promise.all` the function returned, a
//!   converted promise) is that task's as well, marked where it is made (`schedBox`): its result is
//!   transferred where the promises it awaits finish (#7265).
//!
//! [`Cx::lazy_hands`] says which of them a function may return: `spawn` starts what stays, as
//! `spawned_value` (kept.rs) does a promise the program kept. Of a call through a function value or
//! an interface it can't know, and asks the promise (std's `schedPromiseStays`). Such a call is
//! given copies (spawn_args.rs), so a promise of the second kind is no matter for them but where
//! it was given something else, a module's object say: the function that returns it marks it
//! (`schedCallStays`), unless it hands on nothing but its own parameters.
//!
//! A call written in the `spawn` is the new task's, its arguments transferred as its state is made
//! (ctor.rs `state_from_call`). In the function itself that it calls (`spawn(walk(k))` in `walk`) the
//! state's layout isn't known yet: the call boxes it, and [`Work::AsyncHand`] transfers what is in it.

use velt_sema::hir::{self, DefId, Intrinsic, LocalId, PassMode, TyId, TyKind};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// In the alignment `schedBox` gets: the promise awaits others that the task making it runs.
pub(super) const STAYS: i128 = 1 << 32;

/// [`Cx::lazy_hands`]: a promise that awaits others, which stays if its result holds anything
/// counted.
const JOIN: u32 = 1;
/// [`Cx::lazy_hands`]: an async function's call given nothing but plain values and new ones.
const PLAIN: u32 = 2;
/// [`Cx::lazy_hands`]: a call given anything else, or one nothing is known of.
const CALL: u32 = 4;

impl Cx<'_> {
    /// Which promises the synchronous function `d` may return unstarted: `JOIN`, `PLAIN` and
    /// `CALL`, or 0. Memoized; from the types as declared, the same in every pass.
    pub(in crate::lower) fn lazy_hands(&mut self, d: DefId) -> u32 {
        crate::lower::record::answer("lazy_hands", d, |_| self.find_lazy_hands(d))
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
            hir::Callee::Def(d, _) if self.is_async_fn(*d) => {
                let given = self.fn_def(*d).captures.is_empty();
                match given && args.iter().all(|a| self.fresh(a)) {
                    true => PLAIN,
                    false => CALL,
                }
            }
            hir::Callee::Def(d, _) => self.lazy_hands(*d),
            hir::Callee::Intrinsic(Intrinsic::PromiseWiden | Intrinsic::PromiseSame) => {
                args.last().map_or(0, |p| self.call_hands(p))
            }
            hir::Callee::Intrinsic(Intrinsic::PromiseAll) => JOIN,
            hir::Callee::Intrinsic(_) => 0,
            _ => JOIN | CALL,
        }
    }

    /// Are the parameters and captures of async function `d` plain values?
    fn takes_plain(&mut self, d: DefId) -> bool {
        self.fn_def(d).params.iter().all(|p| self.plain(p.ty))
    }

    /// Is `e` a plain value, or a literal of such, which nothing else holds?
    fn fresh(&self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::ArrayLit(xs) => xs.iter().all(|x| self.fresh(x)),
            K::AdtLit { fields, spread, .. } if spread.is_none() => {
                fields.iter().all(|x| self.fresh(x))
            }
            _ => self.plain(e.ty),
        }
    }

    /// Is `t`, as declared, a number, a string or the like?
    fn plain(&self, mut t: TyId) -> bool {
        while let TyKind::Option(of, _) = self.raw_kind(t) {
            t = *of;
        }
        matches!(
            self.raw_kind(t),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit
        )
    }

    /// Does the call `p` hold anything of the task that makes it?
    fn holds_given(&mut self, p: &hir::Expr) -> bool {
        let hands = self.call_hands(p);
        self.holds(hands)
    }

    /// Is one of `hands` a call that holds something of the task that makes it? A call's state
    /// holds the async context too, whose count is not atomic (context.rs).
    fn holds(&self, hands: u32) -> bool {
        hands & CALL != 0 || hands & PLAIN != 0 && self.context_frame_ty().is_some()
    }
}

/// The parameters and captures of `f`, when its body is the `return` of one value: they hold what
/// its caller gave.
pub(in crate::lower) fn own_params(f: &hir::FnDef) -> Vec<LocalId> {
    let b = &f.body.block;
    let only = match (b.stmts.as_slice(), &b.value) {
        ([], Some(_)) => true,
        ([s], None) => matches!(s.kind, hir::StmtKind::Return(Some(_))),
        _ => false,
    };
    match only {
        true => f.params.iter().map(|p| p.local).collect(),
        false => vec![],
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The value `v` of the expression `e`, just returned: where it is the promise of a call left
    /// unstarted (lazy_return.rs) that was given more than this function's parameters, the call is
    /// marked as this task's (module docs).
    pub(in crate::lower) fn mark_returned(&mut self, e: &hir::Expr, v: &Operand) {
        if self.dead() || !self.lazy_return(e) || !self.cx.holds_given(e) {
            return;
        }
        let hir::ExprKind::Call { callee, args } = &e.kind else {
            return;
        };
        let known = match callee {
            hir::Callee::Indirect(f) => self.own_part(f),
            _ => true,
        };
        // (The async context of the call is this task's in any case.)
        let context = self.cx.context_frame_ty().is_some();
        if known && !context && args.iter().all(|a| self.own_part(a)) {
            return;
        }
        let f = self.as_usize(v.clone());
        _ = hooks::sched_call_stays(self, ty::USize::arg(f)).emit(self);
    }

    /// Is `e` a plain value or a part of one of `own_params`, or made of such, and changes nothing as
    /// it is worked out? `work(k.push(shared.item), k)` puts what this task holds into `k` first.
    fn own_part(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Lit(_) => true,
            K::Local(id, _) => self.cx.plain(e.ty) || self.own_params.contains(id),
            // (A read through a proxy runs its trap.)
            K::Field { base: x, .. } => {
                let of = self.sub(x.ty);
                !self.cx.proxiable(of) && self.own_part(x)
            }
            K::Upcast(x) | K::WrapSome(x) | K::Cast(x) => self.own_part(x),
            K::Unary { expr: x, .. } => self.own_part(x),
            K::Binary { lhs, rhs, .. } => self.own_part(lhs) && self.own_part(rhs),
            K::ArrayLit(xs) => xs.iter().all(|x| self.own_part(x)),
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.iter().all(|x| self.own_part(x)),
            _ => false,
        }
    }

    /// The promise `fut` (type `t`) that the call or closure `p` gave for `spawn`, maybe unstarted:
    /// this task starts it where it stays (module docs).
    pub(super) fn start_staying(&mut self, p: &hir::Expr, fut: &Operand, t: TyId) {
        if self.dead() {
            return;
        }
        let (hands, known) = match &p.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, targs),
                ..
            } if self.cx.is_async_fn(*d) => return self.hand_state(*d, targs, fut),
            // Its converted promise too, whose wrapper no function starts (widen.rs).
            hir::ExprKind::Closure(d) => (self.cx.lazy_hands(*d) | JOIN, true),
            hir::ExprKind::Call {
                callee: hir::Callee::Def(..),
                ..
            } => (self.cx.call_hands(p), true),
            _ => (self.cx.call_hands(p), false),
        };
        if self.cx.holds(hands) {
            if known {
                return self.start_kept(fut.clone(), t);
            }
        } else {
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
        let hands = self.cx.call_hands(p);
        // Nobody copied what the call was given.
        if self.cx.holds(hands) || hands & JOIN == 0 {
            return Self::cbool(self.cx.holds(hands));
        }
        let f = self.as_usize(fut.clone());
        hooks::sched_stays(self, ty::USize::arg(f)).emit(self).op()
    }

    /// The promise `fut` of a call of `def<targs>`, unstarted, goes to a new task with what it was
    /// given (module docs).
    fn hand_state(&mut self, def: DefId, targs: &[TyId], fut: &Operand) {
        let hands = match self.cx.takes_plain(def) {
            true => PLAIN,
            false => CALL,
        };
        if !self.cx.holds(hands) {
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
            lw.xfer_given(ty, |lw| lw.transfer_root_in_place(at, ty));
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
