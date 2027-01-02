//! The root of `main` in a program that lends the first thread to a foreign event loop (#2187
//! step 9, docs/internals/design/foreign-loop.md): natively, before the root runs, std is handed
//! the code that tells whether it failed (`MainFailed`) and the code that runs after it
//! (`MainFinish`, as on a JS host: the uncaught error, the exit code), with the root's state. A
//! root that ends while worker 0 is in a foreign loop can't return to `velt_main` until that loop
//! returns, so std ends the program from there when it failed, as Node does for an uncaught error
//! with work still pending (sched_foreign_loop.velt `rootLeft`). A root that returned 0 runs
//! the code after it as usual, once the loop returns. Only a program that notes `foreignLoop`
//! (velt/task's `ForeignLoop.run`) gets either.

use velt_sema::hir::TyKind;

use super::entry::sync_root_ty;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind, Work};
use crate::vir::{BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl<'c, 'h> FnLower<'c, 'h> {
    /// Before the root of `main` with its state at `state` runs (natively): in a program that
    /// notes `foreignLoop`, std is handed `MainFailed`, `MainFinish` and `state` (module docs).
    pub(super) fn foreign_root(&mut self, state: &Operand) {
        if !self.cx.std_used("foreignLoop") {
            return;
        }
        let failed = super::cfunc(self.cx.func(Work::MainFailed));
        let finish = super::cfunc(self.cx.func(Work::MainFinish));
        let failed = self.as_usize(failed);
        let finish = self.as_usize(finish);
        let state = self.as_usize(state.clone());
        let (failed, finish, state) = (
            ty::USize::arg(failed),
            ty::USize::arg(finish),
            ty::USize::arg(state),
        );
        hooks::sched_foreign_root(self, failed, finish, state).emit(self);
    }

    /// A library's root `poll`, its state of `size` bytes at `state`, goes to std
    /// (sched_library.velt), which moves the state to the heap and runs the first turn.
    pub(super) fn library_root(&mut self, poll: Operand, state: &Operand, size: u64) {
        let failed = super::cfunc(self.cx.func(Work::MainFailed));
        let finish = super::cfunc(self.cx.func(Work::MainFinish));
        let [poll, state, failed, finish] =
            [poll, state.clone(), failed, finish].map(|o| self.as_usize(o));
        hooks::sched_library_main(
            self,
            ty::USize::arg(poll),
            ty::USize::arg(state),
            ty::U64::arg(cint(size as i128, Ty::U64)),
            ty::USize::arg(failed),
            ty::USize::arg(finish),
        )
        .emit(self);
    }

    /// After an exported function's call, in a program that notes `foreignLoop`: what a foreign
    /// loop's handler made ready on the first thread between `runReady()`s wakes the loop
    /// (sched_foreign_loop.velt `calledBack`).
    pub(super) fn foreign_called_back(&mut self) {
        if self.cx.std_used("foreignLoop") {
            hooks::sched_foreign_called_back(self).emit(self);
        }
    }

    /// Before a call of a C function the program declares (`std`: std declares it, or the code
    /// is std's), in a program that notes `foreignLoop`: the module lock the foreign loop's code
    /// holds goes (sched_foreign_loop.velt `beforeC`), so the loop never waits in C with it.
    /// What it answers is [`Self::foreign_after_c`]'s, once the call returned.
    pub(super) fn foreign_before_c(&mut self, std: bool) -> Option<Operand> {
        let used = !std && self.cx.std_used("foreignLoop");
        used.then(|| hooks::sched_foreign_before_c(self).emit(self).op())
    }

    /// The C call that [`Self::foreign_before_c`] answered `had` for returned: the loop's code holds
    /// the module lock again if it did (`afterC`).
    pub(super) fn foreign_after_c(&mut self, had: Option<Operand>) {
        if let Some(had) = had {
            hooks::sched_foreign_after_c(self, ty::U8::arg(had)).emit(self);
        }
    }

    /// `(state: ptr) -> u32`: 1 when the root of `main` whose state is at `state` failed (it threw,
    /// or returned an exit code other than 0), else 0; it reports and drops nothing.
    pub(super) fn build_main_failed(cx: &'c mut super::Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let state = lw.new_local(Ty::Ptr, Some("state".into()));
        let def = (lw.cx.hir.entry()).unwrap_or_else(|| super::ice("a main root without a main"));
        lw.push_scope(ScopeKind::Block);
        let f = lw.cx.fn_def(def);
        let throws = lw.cx.fn_throws(def, &[]);
        // Where the result is and whether it is a `Result`, as `async_main_tail` and
        // `sync_main_tail` read it.
        let (res_ty, ret, is_result) = if f.is_async {
            let info = (lw.cx.async_info(def, &[]))
                .unwrap_or_else(|| super::ice("async main has no state layout"));
            (info.result, lw.cx.async_result(f), throws.is_some())
        } else {
            let ret = f.ret;
            let abi = lw.cx.ret_abi(ret, throws);
            let rt = sync_root_ty(abi.ret, abi.out, throws);
            (rt, ret, throws.is_some() && abi.out.is_some())
        };
        let res = proj(&Place::local(state), Proj::Deref(res_ty));
        let failed = match throws {
            Some(err) if is_result => {
                let tag = Operand::Copy(proj(&res, Proj::Field(0)));
                let is_err =
                    lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
                if lw.cx.ty(ret) == Ty::I32 {
                    let rty = lw.cx.intern(TyKind::Result(ret, err));
                    let ov = lw.cx.view(rty, 0);
                    let ok = Operand::Copy(proj(&proj(&res, Proj::Cast(ov)), Proj::Field(1)));
                    let nonzero =
                        lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, ok, cint(0, Ty::I32)));
                    lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, is_err, nonzero))
                } else {
                    is_err
                }
            }
            _ if res_ty == Ty::I32 => {
                let code = Operand::Copy(res);
                lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, code, cint(0, Ty::I32)))
            }
            _ => cint(0, Ty::Bool),
        };
        let out = lw.rvalue_temp(Ty::U32, Rvalue::Cast(failed, Ty::U32));
        lw.terminate(Terminator::Return(out));
        lw.scopes.clear();
        lw.finish("_Gmain_failed".into(), vec![Ty::Ptr], Ty::U32)
    }
}
