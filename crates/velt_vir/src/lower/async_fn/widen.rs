//! `Intrinsic::PromiseWiden`: a `Promise<T, E1>` used where a `Promise<T, E2>` is expected
//! (`E2` allows every error of `E1`; `E1` may be `never`), or a `Promise<never, E1>` where a
//! `Promise<U, E2>` is (it gives no value), or a promise of a narrower value for a method that
//! gives a wider one. The two have different result slots
//! (`T` or `Result<T, E1>` vs `Result<T, E2>`), so the promise is boxed in a small compiled
//! wrapper. Its state is `{ result: Result<T, E2> @0, inner: VeltFut*, polled: u8 }`; its poll
//! polls `inner` and, once it is ready, converts the inner slot (a value becomes `Ok`, an `Err`
//! is widened like a rethrown error) and frees `inner`. The `any` that a call through `any`
//! threw may stand where `E2` holds less: an error `E2` holds goes on as one, any other is
//! reported as uncaught (`any_error_into`).
//!
//! The wrapper stays lazy, so dropping it drops `inner` at once, like a `Promise.race` loser: a
//! runtime leaf (a timer, a signal wait) is cancelled and a started promise keeps running. A
//! wrapper used as a value starts `inner` instead (`schedStart`), so a widened call runs
//! when it is created; a race can't be started, so its wrapper is (`promise_widen`). Such an `inner`
//! that can reject is watched as any stored promise is, and handled with the wrapper (std's
//! `schedConverts`, #6682). Any other `inner` is marked handled while wrapped: a combinator that polled the wrapper, or handled it (`Promise.all`
//! that settles on an earlier input before polling this one), and drops it handles the rejection,
//! like JS. A wrapper dropped without either (a stored promise nobody awaited) restores `inner`'s
//! report of an unclaimed rejection (#4158).

use velt_sema::hir::{self, TyId, TyKind};

use super::kept::{is_race, STAYS};
use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{AggId, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// `{ result: Result<T, E2>, inner: ptr, polled: u8 }` state of the wrapper producing
    /// promise type `to`. std finds `inner` from the state's end, 16 bytes before it
    /// (sched_share_alias.velt `innerAt`): fields keep this order at their natural alignment, so
    /// the last word holds `polled` whatever `result` is.
    pub(in crate::lower) fn widen_agg(&mut self, to: TyId) -> AggId {
        crate::lower::record::answer("widen", to, || self.find_widen_agg(to))
    }

    fn find_widen_agg(&mut self, to: TyId) -> AggId {
        if let Some(&a) = self.lay.widen_boxes.get(&to) {
            return a;
        }
        let slot = self.promise_slot(to);
        // A `Promise<never>` widened to a `Promise<void>` (`[note, stop]`) has no result: a
        // placeholder byte keeps the fields where the poll and drop functions look (#4357).
        let st = match self.ty(slot) {
            Ty::Unit => Ty::U8,
            st => st,
        };
        let a = self.new_agg("promise widen".into(), &[st, Ty::Ptr, Ty::U8]);
        self.lay.widen_boxes.insert(to, a);
        a
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// `p` (a promise of type `p.ty`) as a promise of type `ty` (see module docs); `start`: the
    /// result is used as a value (not awaited or spawned right away), so `p` starts now.
    pub(super) fn promise_widen(&mut self, p: &hir::Expr, ty: TyId, start: bool) -> Operand {
        let view = std::mem::take(&mut self.view_widen);
        let (from, to) = (self.sub(p.ty), self.sub(ty));
        if start && from == to && matches!(p.kind, hir::ExprKind::Call { .. }) {
            // Nothing to convert, and the call's promise is kept: started here only where its
            // callee left it unstarted, as without the conversion (start.rs).
            return self.expr(p);
        }
        let fut = self.held_promise(p);
        if self.dead() {
            return unit();
        }
        if from == to {
            // One promise type (promise_payloads.rs): the promise itself.
            let own = Operand::Copy(Place::local(self.copy_to_temp(fut, Ty::Ptr)));
            if start {
                let drop = self.unclaimed_drop_fn(from);
                self.sched_job(Job::FutStartRejecting, vec![own.clone(), drop], None);
            }
            return self.own_value(own, from);
        }
        if view && self.cx.promise_error(from).is_some() {
            return self.widen_view(fut, from, to);
        }
        if start && is_race(p) {
            // A race is a future of its own, which can't be started: the wrapper is, as the box of
            // a race kept without a conversion is (kept.rs). Lazy, it would be polled as the child
            // of a combinator, on no task the race knows, and settle without the step Node takes
            // (#6256).
            let w = self.widen_fut(fut, from, to, false, None);
            self.start_kept(w.clone(), to);
            return w;
        }
        // One of a call that didn't start yet awaits nothing here, or what that call's does.
        let unstarted = (!start && !self.made_here(p))
            .then(|| (self.awaits_here(p, &fut)).unwrap_or_else(|| Self::cbool(false)));
        self.widen_fut(fut, from, to, start, unstarted)
    }

    /// The owned promise `fut` of type `from`, an operand's before a later one that awaits
    /// (all_early.rs `converted_early`), in a wrapper of promise type `to` that awaits a view of
    /// it: `fut` starts (reporting a rejection nobody claims, as a stored promise does) and is
    /// shared, the wrapper taking a view (`schedFutViews`), whose take claims nothing, as
    /// `PromiseSame`'s does (same.rs). A rejection nobody claimed by the checkpoint is the shared
    /// promise's to report (sched_share_watch.velt); the literal, the call or the combinator
    /// that takes the wrapper claims it (sched_share_alias.velt `claimed`). The wrapper stays
    /// lazy: started, its take would wait a microtask step for a promise that settled already,
    /// and a combinator would see another input first.
    fn widen_view(&mut self, fut: Operand, from: TyId, to: TyId) -> Operand {
        let own = self.copy_to_temp(fut, Ty::Ptr);
        let own = Operand::Copy(Place::local(own));
        let drop = self.unclaimed_drop_fn(from);
        self.sched_job(Job::FutStartRejecting, vec![own.clone(), drop], None);
        self.sched_job(Job::FutViews, vec![cint(1, Ty::U8)], None);
        let view = self.share_value(own.clone(), from);
        self.sched_job(Job::FutViews, vec![cint(0, Ty::U8)], None);
        let view = self.copy_to_temp(view, Ty::Ptr);
        self.fut_drop_call(vec![own]);
        self.widen_fut(Operand::Copy(Place::local(view)), from, to, false, None)
    }

    /// The owned promise `fut` of type `from` in a wrapper of promise type `to` (module docs);
    /// `to`'s value type may also be `any` / `unknown`, which the value is boxed into
    /// (`widen_slot`; a promise awaited through `any`, any_await.rs). `unstarted`: `fut` is one a
    /// call gave that may not run yet, with whether it awaits what this task runs (kept.rs
    /// `awaits_here`); any other `fut` is this task's.
    pub(in crate::lower) fn widen_fut(
        &mut self,
        fut: Operand,
        from: TyId,
        to: TyId,
        start: bool,
        unstarted: Option<Operand>,
    ) -> Operand {
        let inner = self.temp(Ty::Ptr);
        self.assign(Place::local(inner), Rvalue::Use(fut));
        let held = Operand::Copy(Place::local(inner));
        let from_slot = self.cx.promise_slot(from);
        let quiet = self
            .result_drop_fn(from_slot)
            .unwrap_or_else(|| cint(0, Ty::Ptr));
        // Kept as a value, one that can reject stays watched, as a stored promise that needs no
        // conversion is: a rejection nobody claims by the checkpoint is reported then (#6682).
        let watched = start && self.cx.promise_error(from).is_some();
        if watched {
            let report = self.unclaimed_drop_fn(from);
            self.sched_job(Job::FutStartRejecting, vec![held.clone(), report], None);
        } else {
            // Taken before it starts: it is never watched for a rejection.
            self.wrapped_handled(held.clone(), quiet.clone(), false);
            if start {
                self.sched_job(Job::FutStart, vec![held.clone(), quiet.clone()], None);
            }
        }
        let wa = self.cx.widen_agg(to);
        let w = self.temp(Ty::Agg(wa));
        self.assign(
            proj(&Place::local(w), Proj::Field(1)),
            Rvalue::Use(held.clone()),
        );
        let unpolled = Rvalue::Use(cint(0, Ty::U8));
        self.assign(proj(&Place::local(w), Proj::Field(2)), unpolled);
        let (size, align) = self.cx.size_align(Ty::Agg(wa));
        let poll = cfunc(self.cx.func(Work::WidenPoll(from, to)));
        let drop = cfunc(self.cx.func(Work::WidenDrop(from, to)));
        let wp = self.addr(Place::local(w));
        let args = vec![
            poll,
            drop,
            wp,
            cint(size as i128, Ty::U64),
            self.staying_align(align, unstarted),
        ];
        let d = self.temp(Ty::Ptr);
        self.sched_job(Job::FutBox, args, Some(Place::local(d)));
        // In JS it is the same promise (`===`, `Set` keys; #1682).
        let to_slot = self.cx.promise_slot(to);
        let to_quiet = self
            .result_drop_fn(to_slot)
            .unwrap_or_else(|| cint(0, Ty::Ptr));
        let boxed = Operand::Copy(Place::local(d));
        if watched {
            // And whoever handles the wrapper handles `inner`.
            let args = [boxed, held, quiet, to_quiet].map(|a| self.as_usize(a));
            let [w, f, quiet, to_quiet] = args.map(ty::USize::arg);
            hooks::sched_converts(self, w, f, quiet, to_quiet).emit(self);
        } else {
            self.sched_job(Job::FutAlias, vec![boxed, held, to_quiet], None);
        }
        self.owned_result(Some(d), to)
    }

    /// The alignment a wrapper is boxed with, and in it whether it awaits what this task runs
    /// (`schedBox`): always, but for one of a call's promise that didn't start (`widen_fut`).
    fn staying_align(&mut self, align: u32, unstarted: Option<Operand>) -> Operand {
        let Some(stays) = unstarted else {
            return cint(align as i128 | STAYS, Ty::U64);
        };
        let stays = self.rvalue_temp(Ty::U64, Rvalue::Cast(stays, Ty::U64));
        let mark = Rvalue::Binary(BinOp::Mul, stays, cint(STAYS, Ty::U64));
        let mark = self.rvalue_temp(Ty::U64, mark);
        let align = cint(align as i128, Ty::U64);
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, mark, align))
    }

    /// The wrapper takes the promise `fut`, its rejection dropped with `drop`,
    /// quietly, or gives it back unpolled (`back`; `drop` reports): std's `schedWrapped`, which
    /// claims no shared promise (a combinator's `schedHandled` does), and `schedGivenBack`.
    fn wrapped_handled(&mut self, fut: Operand, drop: Operand, back: bool) {
        let (fut, drop) = (self.as_usize(fut), self.as_usize(drop));
        let (fut, drop) = (ty::USize::arg(fut), ty::USize::arg(drop));
        if back {
            hooks::sched_given_back(self, fut, drop).emit(self);
        } else {
            hooks::sched_wrapped(self, fut, drop).emit(self);
        }
    }

    /// The promise `e` as an owned holder for a wrapper that converts it (`PromiseWiden`) or
    /// stands for it (`PromiseSame`). A variable or field read without a move stays its owner's:
    /// `widen(p)`, where `widen` borrows its `Promise<T, E>` param and `p` is awaited later, gets
    /// a share of `p` (#2999), not `p` taken out of its place as an `await` takes it
    /// ([`take_promise`](Self::take_promise)).
    pub(super) fn held_promise(&mut self, e: &hir::Expr) -> Operand {
        use hir::ExprKind as K;
        use hir::UseMode::Move;
        let kept = match &e.kind {
            K::Local(_, m)
            | K::Field { mode: m, .. }
            | K::Index { mode: m, .. }
            | K::UnwrapSome(_, m)
            | K::UnwrapVariant { mode: m, .. } => *m != Move,
            _ => false,
        };
        if !kept {
            return self.take_promise(e);
        }
        let v = self.expr(e);
        if self.dead() {
            return v;
        }
        let ty = self.sub(e.ty);
        self.share_value(v, ty)
    }

    /// `(state, cx) -> u32` of the widening wrapper (see module docs).
    pub(in crate::lower) fn build_widen_poll(cx: &'c mut Cx<'h>, from: TyId, to: TyId) -> Function {
        let wa = cx.widen_agg(to);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let cxl = lw.new_local(Ty::Ptr, Some("cx".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(wa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
        lw.assign(proj(&base, Proj::Field(2)), Rvalue::Use(cint(1, Ty::U8)));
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
        let src = lw.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, inner.clone(), cint(16, Ty::U64)),
        );
        let src = lw.operand_place(src, Ty::Ptr);
        lw.widen_slot(&src, &proj(&base, Proj::Field(0)), from, to);
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(cint(1, Ty::U32)));
        let sym = format!(
            "_Gwiden_poll_{}_{}",
            lw.cx.type_symbol(from),
            lw.cx.type_symbol(to)
        );
        lw.finish(sym, vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// Move the inner result slot at `*src` (of promise type `from`) into `out`, the
    /// `Result<T, E2>` slot of promise type `to`.
    fn widen_slot(&mut self, src: &Place, out: &Place, from: TyId, to: TyId) {
        // A promise held as `any`, cast to a promise type (any_promise_cast.rs).
        if self.narrows(from, to) {
            return self.narrow_slot(src, out, from, to);
        }
        let to_slot = self.cx.promise_slot(to);
        let TyKind::Result(t, e2) = self.cx.kind(to_slot) else {
            // A `Promise<never>` (no value, no error) as a `Promise<U>`: nothing ever arrives,
            // so the slot (a `U`) gets a zero value (#3644).
            let never = matches!(self.cx.kind(from), TyKind::Promise(v, _) if matches!(self.cx.kind(v), TyKind::Never));
            if !never {
                // Neither promise can reject (an `E` that is `never` here, as for an async
                // function passed where `(…) => Promise<T, E> throws F` is expected, #5246): the
                // value as it is.
                let (TyKind::Promise(t1, _), None) =
                    (self.cx.kind(from), self.cx.promise_error(from))
                else {
                    ice("widened promise without an error type");
                };
                let (vt, vt1) = (self.cx.ty(to_slot), self.cx.ty(t1));
                if vt != Ty::Unit || vt1 != Ty::Unit {
                    let v = match vt1 {
                        Ty::Unit => unit(),
                        _ => Operand::Copy(proj(src, Proj::Deref(vt1))),
                    };
                    self.widen_value(v, t1, to_slot, out);
                }
                return;
            }
            // A `Promise<void>` has no slot to fill (its placeholder byte, `widen_agg`).
            let vt = self.cx.ty(to_slot);
            if vt != Ty::Unit {
                let zero = self.zero_value(vt);
                self.assign(out.clone(), Rvalue::Use(zero));
            }
            return;
        };
        let t1 = match self.cx.kind(from) {
            TyKind::Promise(t1, _) => t1,
            _ => ice("widened value that is no promise"),
        };
        let (vt, vt1) = (self.cx.ty(t), self.cx.ty(t1));
        let (ok_view, err_view) = (self.cx.view(to_slot, 0), self.cx.view(to_slot, 1));
        let Some(e1) = self.cx.promise_error(from) else {
            // `Promise<T>`: the value becomes `Ok`.
            if vt != Ty::Unit || vt1 != Ty::Unit {
                let v = match vt1 {
                    Ty::Unit => unit(),
                    _ => Operand::Copy(proj(src, Proj::Deref(vt1))),
                };
                let dst = proj(&proj(out, Proj::Cast(ok_view)), Proj::Field(1));
                self.widen_value(v, t1, t, &dst);
            }
            self.assign(proj(out, Proj::Field(0)), Rvalue::Use(cint(0, Ty::U8)));
            return;
        };
        let from_slot = self.cx.promise_slot(from);
        let fv = self.cx.ty(from_slot);
        let inner = proj(src, Proj::Deref(fv));
        let tag = Operand::Copy(proj(&inner, Proj::Field(0)));
        let is_err = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
        let (err_bb, ok_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_err, err_bb, ok_bb);
        self.switch_to(ok_bb);
        if vt != Ty::Unit || vt1 != Ty::Unit {
            let fok = self.cx.view(from_slot, 0);
            let v = match vt1 {
                Ty::Unit => unit(),
                _ => Operand::Copy(proj(&proj(&inner, Proj::Cast(fok)), Proj::Field(1))),
            };
            let dst = proj(&proj(out, Proj::Cast(ok_view)), Proj::Field(1));
            self.widen_value(v, t1, t, &dst);
        }
        self.assign(proj(out, Proj::Field(0)), Rvalue::Use(cint(0, Ty::U8)));
        self.goto(done);
        self.switch_to(err_bb);
        let ferr = self.cx.view(from_slot, 1);
        let e = Operand::Copy(proj(&proj(&inner, Proj::Cast(ferr)), Proj::Field(1)));
        // Boxing into `unknown` makes temporaries: this function has no scope of its own.
        let scoped = self.scopes.is_empty();
        if scoped {
            self.push_scope(crate::lower::ScopeKind::Temps);
        }
        // The `any` of a call through `any` (velt_sema `rejects_any_call`): as the errors `E2` holds.
        let less = self.cx.hir.any_impl().is_some() && e1 == self.cx.any_ty();
        let widened = match less && !self.takes_error(e2, e1) {
            true => self.any_error_into(e, e2),
            false => self.widen_error(e, e1, e2),
        };
        if scoped {
            self.pop_scope();
        }
        if self.cx.ty(e2) != Ty::Unit {
            let dst = proj(&proj(out, Proj::Cast(err_view)), Proj::Field(1));
            self.assign(dst, Rvalue::Use(widened));
        }
        self.assign(proj(out, Proj::Field(0)), Rvalue::Use(cint(1, Ty::U8)));
        self.goto(done);
        self.switch_to(done);
    }

    /// The settled value `v` of type `t1` moved into `dst`, of type `t`: the same type, a wider
    /// one (a method's `Promise<Dog>` for the base method's `Promise<Animal>`, velt_sema
    /// `covariant::promise_as`), or `any` / `unknown`, which it is boxed into (a promise awaited
    /// through `any`).
    fn widen_value(&mut self, v: Operand, t1: TyId, t: TyId, dst: &Place) {
        // A `Promise<never, E>` widened to another value type: it gives no value, so this branch
        // never runs; the slot gets a zero value.
        if matches!(self.cx.kind(t1), TyKind::Never) {
            let vt = self.cx.ty(t);
            let zero = self.zero_value(vt);
            self.assign(dst.clone(), Rvalue::Use(zero));
            return;
        }
        if t1 == t {
            if self.cx.ty(t) != Ty::Unit {
                self.assign(dst.clone(), Rvalue::Use(v));
            }
            return;
        }
        // A narrower value, as an error is widened: a `Dog` as an `Animal`, a `number` as a
        // `number | string` or a `number | null`.
        if !self.cx.is_dynamic(t) {
            let w = self.widen_error(v, t1, t);
            self.assign(dst.clone(), Rvalue::Use(w));
            return;
        }
        // Boxing makes temporaries: this function has no scope of its own.
        let scoped = self.scopes.is_empty();
        if scoped {
            self.push_scope(crate::lower::ScopeKind::Temps);
        }
        let vt = self.cx.ty(t);
        let zero = self.zero_value(vt);
        self.assign(dst.clone(), Rvalue::Use(zero));
        self.any_into(v, t1, t, dst);
        if scoped {
            self.pop_scope();
        }
    }

    /// `(state)` of the widening wrapper, unfinished: drop the inner promise, which reports its
    /// rejection again if the wrapper was never polled.
    pub(in crate::lower) fn build_widen_drop(cx: &'c mut Cx<'h>, from: TyId, to: TyId) -> Function {
        let wa = cx.widen_agg(to);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(wa)));
        let polled = Operand::Copy(proj(&base, Proj::Field(2)));
        let never = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, polled, cint(0, Ty::U8)));
        let (check, restore, done) = (lw.new_block(), lw.new_block(), lw.new_block());
        lw.branch(never, check, done);
        lw.switch_to(check);
        // Not polled, but a combinator handled the wrapper: nothing to give back (#4158).
        let state = lw.as_usize(Operand::Copy(Place::local(st)));
        let handled = hooks::sched_box_handled(&mut lw, ty::USize::arg(state))
            .emit(&mut lw)
            .op();
        lw.branch(handled, done, restore);
        lw.switch_to(restore);
        let report = lw.unclaimed_drop_fn(from);
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
        lw.wrapped_handled(inner, report, true);
        lw.goto(done);
        lw.switch_to(done);
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(unit()));
        let sym = format!(
            "_Gwiden_drop_{}_{}",
            lw.cx.type_symbol(from),
            lw.cx.type_symbol(to)
        );
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }
}
