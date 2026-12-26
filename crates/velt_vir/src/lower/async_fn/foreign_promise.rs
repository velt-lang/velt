//! The promise of an async extern whose result is foreign (foreign.rs): the runtime or a native
//! library writes the result slot in its foreign layout, so the extern's future is wrapped in a
//! small compiled future that adopts the slot into the native layout once it is ready. Every use
//! of the promise (an `await`, `Promise.all`, a value kept and awaited later, a promise returned
//! to a caller) then reads a native slot. Its state is `{ result: T @0, inner: VeltFut* }`; its
//! poll polls `inner` and, once ready, adopts the inner slot and frees `inner`; its drop (when
//! unfinished) drops `inner`, which cancels the extern's work. Extern promises do not reject, so
//! there is no error to carry; one whose type has the layout of one that does
//! (promise_payloads.rs) is wrapped too, its result written as the fulfilled one.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{AggId, BinOp, Function, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// `{ result: T, inner: ptr }` state of the adopting wrapper of promise type `p`.
    pub(in crate::lower) fn adopt_agg(&mut self, p: TyId) -> AggId {
        crate::lower::record::answer("adopt", p, |_| self.find_adopt_agg(p))
    }

    fn find_adopt_agg(&mut self, p: TyId) -> AggId {
        if let Some(&a) = self.lay.adopt_boxes.get(&p) {
            return a;
        }
        let slot = self.promise_slot(p);
        let st = self.ty(slot);
        let a = self.new_agg("foreign promise".into(), &[st, Ty::Ptr]);
        self.lay.adopt_boxes.insert(p, a);
        a
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The executor's own promise in `fut` (a timer's, a microtask's, what std's `promiseAt` is
    /// given), which leaves a plain result, as a promise of type `ty`: as it is where `await`
    /// takes it right away (`raw`, [`FnLower::awaited_leaf`]), else in the wrapper when the type
    /// has the layout of one that rejects.
    pub(in crate::lower) fn leaf_promise(&mut self, fut: Local, ty: TyId, raw: bool) -> Operand {
        let ty = self.sub(ty);
        let v = self.owned_result(Some(fut), ty);
        match !raw && self.cx.extern_rejects(ty) {
            true => self.adopt_foreign_promise(v, ty),
            false => v,
        }
    }

    /// The type to await `inner` (a promise of type `ty`) as, when it is a call that gives a
    /// promise of the executor's own whose type has the layout of one that rejects: one that
    /// doesn't, and the call then leaves it as it is.
    pub(super) fn awaited_leaf(&mut self, inner: &hir::Expr, ty: TyId) -> Option<TyId> {
        if !self.cx.extern_rejects(ty) {
            return None;
        }
        let mut inner = inner;
        // `await unsafe { promiseAt<void>(f) }`.
        while let hir::ExprKind::Block(b) = &inner.kind {
            inner = b.value.as_ref().filter(|_| b.stmts.is_empty())?;
        }
        let hir::ExprKind::Call { callee, .. } = &inner.kind else {
            return None;
        };
        let leaf = match callee {
            hir::Callee::Intrinsic(hir::Intrinsic::Sleep | hir::Intrinsic::PromiseAt) => true,
            hir::Callee::Def(d, _) => self.cx.executor_extern(*d),
            _ => false,
        };
        if !leaf {
            return None;
        }
        let value = self.cx.promise_result(ty);
        let never = self.cx.intern(TyKind::Never);
        Some(self.cx.intern(TyKind::Promise(value, never)))
    }

    /// The promise `fut` (owned, an async extern's, of type `p`) wrapped so its result is
    /// adopted from the foreign layout (see module docs).
    pub(in crate::lower) fn adopt_foreign_promise(&mut self, fut: Operand, p: TyId) -> Operand {
        if self.dead() {
            return fut;
        }
        if let Operand::Copy(place) = &fut {
            self.take_temp(place);
        }
        let aa = self.cx.adopt_agg(p);
        let w = self.temp(Ty::Agg(aa));
        self.assign(proj(&Place::local(w), Proj::Field(1)), Rvalue::Use(fut));
        let (size, align) = self.cx.size_align(Ty::Agg(aa));
        let poll = cfunc(self.cx.func(Work::AdoptPoll(p)));
        let drop = cfunc(self.cx.func(Work::AdoptDrop(p)));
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
        self.owned_result(Some(d), p)
    }

    /// `(state, cx) -> u32` of the adopting wrapper (see module docs).
    pub(in crate::lower) fn build_adopt_poll(cx: &'c mut Cx<'h>, p: TyId) -> Function {
        let aa = cx.adopt_agg(p);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let cxl = lw.new_local(Ty::Ptr, Some("cx".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(aa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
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
        let slot = lw.cx.promise_result(p);
        let result = proj(&base, Proj::Field(0));
        // One that has the layout of a promise that rejects (promise_payloads.rs) fulfills.
        let to = match lw.cx.extern_rejects(p) {
            true => {
                let whole = lw.cx.promise_slot(p);
                lw.assign(proj(&result, Proj::Field(0)), Rvalue::Use(cint(0, Ty::U8)));
                let ok = lw.cx.view(whole, 0);
                proj(&proj(&result, Proj::Cast(ok)), Proj::Field(1))
            }
            false => result,
        };
        if lw.cx.ty(slot) != Ty::Unit {
            let src = lw.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, inner.clone(), cint(16, Ty::U64)),
            );
            let sp = lw.operand_place(src, Ty::Ptr);
            let ft = lw.cx.foreign_ty(slot);
            lw.adopt_foreign(&proj(&sp, Proj::Deref(ft)), slot, &to);
        }
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(cint(1, Ty::U32)));
        let sym = format!("_Gadopt_poll_{}", lw.cx.type_symbol(p));
        lw.finish(sym, vec![Ty::Ptr, Ty::Ptr], Ty::U32)
    }

    /// `(state)` of the adopting wrapper, unfinished: drop the inner promise.
    pub(in crate::lower) fn build_adopt_drop(cx: &'c mut Cx<'h>, p: TyId) -> Function {
        let aa = cx.adopt_agg(p);
        let mut lw = FnLower::bare(cx, vec![]);
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let base = proj(&Place::local(st), Proj::Deref(Ty::Agg(aa)));
        let inner = Operand::Copy(proj(&base, Proj::Field(1)));
        lw.fut_drop_call(vec![inner]);
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("_Gadopt_drop_{}", lw.cx.type_symbol(p));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }
}
