//! What `spawn` does with a promise that a call gave and that may not have started: a synchronous
//! function returns some calls' promises so (lazy_return.rs). The node says it (std's `schedBox`,
//! its `hand`), as the call at the `spawn` can't know it:
//!
//! - **a promise that awaits others this task runs** (`STAYS`): a `Promise.all` the function
//!   returned, a converted promise. This task starts it, as `spawned_value` (kept.rs) does one
//!   written in the `spawn`: its result is transferred where the promises it awaits finish.
//! - **an async function's call**: its state holds the arguments, which this task may hold too. The
//!   new task runs it from its start, on arguments transferred as those of a call written in the
//!   `spawn` are ([`Work::AsyncHand`]). Where they can't be, it stays.
//! - **one that holds nothing counted** (0) goes as it is.
//!
//! [`Cx::lazy_hands`] says which of them a function may return, so that a `spawn` asks only where
//! there is something to do. Only a program with a `spawn` that may get such a call
//! (`Boxing::lazy_spawns`) has the functions that hand a state over.

use velt_sema::hir::{self, DefId, Intrinsic, PassMode, TyId, TyKind};

use super::AsyncInfo;
use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{Function, Operand, Place, Proj, Terminator, Ty};

/// `schedBox`'s `hand` of a promise that awaits others that the task making it runs.
pub(super) const STAYS: i128 = 1;

/// [`Cx::lazy_hands`]: a promise that stays, if its result holds anything counted.
const JOIN: u32 = 1;
/// [`Cx::lazy_hands`]: an async function's call given nothing but plain values.
const PLAIN: u32 = 2;
/// [`Cx::lazy_hands`]: an async function's call given anything else, or a promise nothing is known of.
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
            hir::Callee::Intrinsic(Intrinsic::PromiseWiden) => {
                args.last().map_or(0, |p| self.call_hands(p))
            }
            hir::Callee::Intrinsic(Intrinsic::PromiseAll) => JOIN,
            hir::Callee::Intrinsic(Intrinsic::PromiseSame) => JOIN | CALL,
            hir::Callee::Intrinsic(_) => 0,
            _ => JOIN | CALL,
        }
    }

    /// Are the parameters and captures of async function `d` numbers and the like?
    fn takes_plain(&mut self, d: DefId) -> bool {
        let f = self.fn_def(d);
        f.params.iter().all(|p| {
            matches!(
                self.raw_kind(p.ty),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Unit
            )
        })
    }

    /// The fields of the initial state of `def<targs>` that hold something to transfer, and
    /// their types; `None` when the state can't leave the task that made it: it borrows from it,
    /// or holds a resource that can't be copied (`uncopyable`).
    fn state_given(
        &mut self,
        def: DefId,
        targs: &[TyId],
        info: &AsyncInfo,
    ) -> Option<Vec<(u32, TyId)>> {
        let f = self.fn_def(def);
        let mut given = vec![];
        for (p, field) in f.params.iter().zip(&info.inputs) {
            let Some(field) = field else { continue };
            let ty = self.subst(p.ty, targs);
            let borrowed = matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut);
            if borrowed && matches!(self.ty(ty), Ty::Agg(_)) {
                return None;
            }
            if !self.root_transfers(ty) {
                continue;
            }
            let l = &f.body.locals[p.local.0 as usize];
            if borrowed || l.boxed || l.weak || self.uncopyable(ty) {
                return None;
            }
            given.push((*field, ty));
        }
        Some(given)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The promise `fut` (type `t`) that the call or closure `p` gave for `spawn`, maybe unstarted,
    /// goes to the new task, or starts here where it is to stay (module docs).
    pub(super) fn hand_lazy(&mut self, p: &hir::Expr, fut: &Operand, t: TyId) {
        if self.dead() {
            return;
        }
        let Some(stays) = self.stays_here(p, fut, t) else {
            return;
        };
        let (start, on) = (self.new_block(), self.new_block());
        self.branch(stays, start, on);
        self.switch_to(start);
        self.start_kept(fut.clone(), t);
        self.goto(on);
        self.switch_to(on);
    }

    /// Whether the promise `fut` (type `t`) that `p` gave for `spawn` is to start on this task; its
    /// state is handed over if not. `None`: no, with nothing to hand over.
    pub(super) fn stays_here(&mut self, p: &hir::Expr, fut: &Operand, t: TyId) -> Option<Operand> {
        let hands = match &p.kind {
            hir::ExprKind::Closure(d) => self.cx.lazy_hands(*d),
            hir::ExprKind::Call { .. } => self.cx.call_hands(p),
            _ => JOIN | CALL,
        };
        // A call's state holds the async context too, whose count is not atomic (context.rs).
        let context = hands & PLAIN != 0 && self.cx.context_frame_ty().is_some();
        if hands & CALL != 0 || context {
            self.cx.note_lazy_spawn();
        } else {
            // Results that hold nothing counted are the new task's own whenever it takes them.
            let slot = self.cx.promise_slot(t);
            if hands & JOIN == 0 || !self.cx.root_holds_counted(slot) {
                return None;
            }
        }
        let f = self.as_usize(fut.clone());
        let stays = hooks::sched_hand_lazy(self, ty::USize::arg(f)).emit(self);
        Some(stays.op())
    }

    /// `schedBox`'s `hand` of the promise of a call of `def<targs>` (module docs).
    pub(super) fn state_hand(&mut self, def: DefId, targs: &[TyId], info: &AsyncInfo) -> Operand {
        if !self.cx.boxing.lazy_spawns.get() {
            return cint(0, Ty::U64);
        }
        match self.cx.state_given(def, targs, info) {
            None => cint(STAYS, Ty::U64),
            Some(given) if given.is_empty() && info.ctx.is_none() => cint(0, Ty::U64),
            Some(_) => cfunc(self.cx.func(Work::AsyncHand(def, targs.to_vec()))),
        }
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
        let given = (cx.state_given(def, targs, &info))
            .unwrap_or_else(|| ice("the state of this call stays on its task"));
        let name = cx.fn_def(def).name.clone();
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let state = proj(&Place::local(st), Proj::Deref(Ty::Agg(info.state)));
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
