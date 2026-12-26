//! `await Promise.all(ps)` of an array the program holds (not a literal, `all.rs`): the join's
//! wrapper state (`all_join`) stays in the awaiting function's frame and its poll and drop are
//! called directly, so no heap future boxes it. That is the boxed promise's `await` (`await_heap`)
//! without the box: the same polls, the same step after it settles and the same result. A join
//! whose children all finished when it was made settles at its first poll, and its results are
//! taken there.

use std::rc::Rc;

use velt_sema::hir::{self, TyId};

use crate::lower::cleanup::Awaited;
use crate::lower::operand::proj;
use crate::lower::{unit, FnLower, Work};
use crate::vir::{Callee, Operand, Place, Proj, Ty};

impl FnLower<'_, '_> {
    /// `await Promise.all(ps)`, `pty` the joined promise's type (module docs).
    pub(super) fn await_all_runtime(&mut self, ps: &hir::Expr, pty: TyId) -> Operand {
        let Some((w, slot)) = self.all_join(ps) else {
            return unit();
        };
        let ty = self.cx.promise_result(pty);
        let err = self.cx.promise_error(pty);
        let poll = self.cx.func(Work::AllPoll(slot));
        let drop = self.cx.func(Work::AllDrop(slot));
        let (k, resume) = self.suspension();
        self.goto(resume);
        self.switch_to(resume);
        let r = self.temp(Ty::U32);
        let cx = self.poll_cx();
        // Cancelled while it waits, the wrapper drops the join and the buffer; once it settled,
        // it has dropped the join itself and its result is the awaiter's.
        let drop_child: Awaited = Rc::new(move |lw| {
            let a = lw.addr(Place::local(w));
            lw.call(Callee::Func(drop), vec![a], None, false);
        });
        self.awaiting(drop_child.clone(), |lw| {
            let a = lw.addr(Place::local(w));
            lw.call(
                Callee::Func(poll),
                vec![a, cx],
                Some(Place::local(r)),
                false,
            );
        });
        self.after_poll(k, Operand::Copy(Place::local(r)), move |lw| drop_child(lw));
        let slot_ty = self.cx.promise_slot(pty);
        let vt = self.cx.ty(slot_ty);
        // The result is at the state's start, as the wrapper's poll leaves it (a boxed array's
        // box over the header).
        let res = (vt != Ty::Unit).then(|| {
            let a = self.addr(Place::local(w));
            let sp = self.operand_place(a, Ty::Ptr);
            self.copy_to_temp(Operand::Copy(proj(&sp, Proj::Deref(vt))), vt)
        });
        // The promise settled: one step before the code after the `await` runs, as in Node.
        self.await_step(move |lw| {
            if let Some(r) = res {
                lw.drop_glue(Place::local(r), slot_ty);
            }
        });
        match (res, err) {
            (Some(r), Some(e)) => self.check_awaited(r, ty, e),
            (Some(r), None) => self.owned_result(Some(r), ty),
            (None, _) => unit(),
        }
    }
}
