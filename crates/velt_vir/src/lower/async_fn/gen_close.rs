//! An error a generator's `finally` throws while the generator is closed early: a loop left by
//! `break` or `return`, or `return()`. As in JavaScript it goes on where the loop is left, or from
//! the call; where an error is what leaves the loop, that one goes on.
//!
//! A loop over a direct call closes its generator by the drop of the local that holds it, which
//! has nowhere to throw to. One whose generator may throw then closes it before, in a `finally`
//! block around the loop: what an exit does with an error of such a block holds for it too.

use std::rc::Rc;

use velt_sema::hir::{self, DefId, Intrinsic, TyId, TyKind};

use super::generator::{GenRef, GEN_RETURNED, GEN_RUNNING, GEN_THREW};
use super::generator::{RETURN_CLOSED, RETURN_RETURNED, RETURN_RUNNING};
use super::{DONE, DROP_BIT};
use crate::lower::{cint, Cx, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The generator's return function's result where its `finally` threw: the error is in the state.
pub(super) const RETURN_THREW: i128 = 3;

impl FnLower<'_, '_> {
    /// May something throw while the generator `def` is closed, whether the generator takes it
    /// itself or hands it on?
    fn close_throws(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        !f.is_async && f.is_generator && self.cx.finally_may_throw(def)
    }

    /// In the drop of an instance of the generator `def` with the state at `state`, whose resume gave
    /// `r`: an error its `finally` threw is uncaught, as one of the `[Symbol.dispose]()` of any
    /// dropped object.
    pub(super) fn report_dropped(
        &mut self,
        def: DefId,
        targs: &[TyId],
        state: vir::Local,
        r: vir::Local,
    ) {
        let f = self.cx.fn_def(def);
        if !f.is_generator || !self.cx.finally_may_throw(def) {
            return;
        }
        let (t, e) = self.cx.gen_args(f, targs);
        let Some(e) = self.cx.error_ty(Some(e)) else {
            return;
        };
        // (An async generator's codes are one more.)
        let code = GEN_THREW + i128::from(f.is_async);
        let r = Operand::Copy(Place::local(r));
        let threw = Rvalue::Binary(BinOp::Eq, r, cint(code, Ty::U32));
        let threw = self.rvalue_temp(Ty::Bool, threw);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(threw, yes, no);
        self.switch_to(yes);
        let at = self.gen_error_slot(Operand::Copy(Place::local(state)), (t, e));
        self.uncaught_error(Operand::Copy(at), e);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(no);
    }

    /// Lowers the loop `lower` with the condition `cond`: where that resumes a generator held in
    /// a local whose close may throw, in a scope that closes it (module docs).
    pub(in crate::lower) fn closing_loop(
        &mut self,
        cond: &hir::Expr,
        lower: impl FnOnce(&mut Self),
    ) {
        let fin = match self.delegates() {
            true => None,
            false => self.close_of_loop(cond),
        };
        let Some(fin) = fin else {
            return lower(self);
        };
        self.push_scope(ScopeKind::Finally(Some(Rc::new(fin))));
        lower(self);
        self.pop_scope();
    }

    /// Is this in the `finally` sema writes around the loop of a `yield*` (velt_sema
    /// `delegate_closing`), which closes the generator itself and tells how that ended?
    fn delegates(&self) -> bool {
        let fin = (self.scopes.iter().rev()).find_map(|s| match &s.kind {
            ScopeKind::Finally(fin) => Some(fin),
            _ => None,
        });
        let Some(Some(b)) = fin else { return false };
        matches!(b.stmts.as_slice(), [hir::Stmt { kind: hir::StmtKind::If { cond, .. }, .. }]
            if matches!(&cond.kind, hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::GeneratorClosing),
                args,
            } if args.is_empty()))
    }

    fn close_of_loop(&mut self, cond: &hir::Expr) -> Option<hir::Block> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::GeneratorResume | Intrinsic::YieldDelegate),
            args,
        } = &cond.kind
        else {
            return None;
        };
        let [g] = args.as_slice() else { return None };
        let hir::ExprKind::Local(l, _) = g.kind else {
            return None;
        };
        let info = &self.info[l.0 as usize];
        // (`gen_object`: a generator that loops over a call of itself.)
        let def = info.gen.as_ref().map(|gen| gen.def).or(info.gen_object)?;
        if !self.close_throws(def) {
            return None;
        }
        let ty = self.cx.intern(TyKind::Int(hir::IntTy::U32));
        let close = hir::Expr {
            kind: hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::GeneratorReturn),
                args: args.clone(),
            },
            ty,
            span: cond.span,
        };
        Some(hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(close),
                span: cond.span,
            }],
            value: None,
            span: cond.span,
        })
    }

    /// After the close of `gr`, a `Generator<t, e>`, gave `r`: where that is `code`, the error its
    /// `finally` threw, thrown here, or dropped on the way of another error.
    pub(super) fn raise_close_error(
        &mut self,
        gr: &GenRef,
        r: &Operand,
        code: Operand,
        (t, e): (TyId, TyId),
    ) {
        let Some(e) = self.cx.error_ty(Some(e)) else {
            return;
        };
        let threw = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, r.clone(), code));
        let (err_bb, ok_bb) = (self.new_block(), self.new_block());
        self.branch(threw, err_bb, ok_bb);
        self.switch_to(err_bb);
        let err = self.gen_thrown(gr, (t, e));
        match self.leaving.by_error {
            true => {
                let et = self.cx.ty(e);
                let held = Place::local(self.copy_to_temp(err, et));
                self.drop_glue(held, e);
                self.goto(ok_bb);
            }
            false => self.route_error(err, e),
        }
        self.switch_to(ok_bb);
    }

    /// Drops the error in the result slot of `def`'s state at `state`, this function's instance.
    fn drop_thrown(&mut self, def: DefId, state: vir::Local) {
        let targs = self.targs.clone();
        let (t, e) = self.cx.gen_args(self.cx.fn_def(def), &targs);
        if let Some(e) = self.cx.error_ty(Some(e)) {
            let at = self.gen_error_slot(Operand::Copy(Place::local(state)), (t, e));
            self.drop_glue(at, e);
        }
    }

    /// Is `fin` the `finally` block of a loop over an iterator, which calls its `return()` (sema
    /// for_iter.rs: `if (<open>) { <iterator>.return(); }`)?
    pub(in crate::lower) fn closes_iterator(&self, fin: &hir::Block) -> bool {
        let [hir::Stmt {
            kind: hir::StmtKind::If { cond, .. },
            ..
        }] = fin.stmts.as_slice()
        else {
            return false;
        };
        let (hir::ExprKind::Local(l, _), Some(def)) = (&cond.kind, self.cx.cur_def) else {
            return false;
        };
        match self.cx.hir.def(def) {
            hir::Def::Fn(f) => {
                (f.body.locals.get(l.0 as usize)).is_some_and(|l| l.name.starts_with("<open@"))
            }
            _ => false,
        }
    }

    /// Lowers `lower`; with `quiet` an error thrown in it is dropped and what follows it goes on:
    /// where an error leaves a loop, what closing its iterator throws doesn't replace it.
    pub(in crate::lower) fn losing_errors(&mut self, quiet: bool, lower: impl FnOnce(&mut Self)) {
        let Some(ty) = (self.cx.hir.types().one_error).filter(|_| quiet && !self.dead()) else {
            return lower(self);
        };
        let vt = self.cx.ty(ty);
        let slot = self.new_local(vt, Some("lost".into()));
        let (handler, after) = (self.new_block(), self.new_block());
        self.push_scope(ScopeKind::Try { handler, slot, ty });
        lower(self);
        self.pop_scope();
        self.goto(after);
        self.switch_to(handler);
        self.drop_glue(Place::local(slot), ty);
        self.goto(after);
        self.switch_to(after);
    }

    /// [`Work::GenReturn`]: `f$return(state, cx) -> u32`, `cx` what it polls with
    /// ([`EXPLICIT_CLOSE`] or null). A running body (tag `GEN_RUNNING`) is left as it is:
    /// [`RETURN_RUNNING`]; a finished one (`DONE`) is [`RETURN_CLOSED`]. Otherwise as the drop,
    /// `DROP_BIT` and a resume, which runs the close path: [`RETURN_RETURNED`] when it ended with
    /// [`GEN_RETURNED`], [`RETURN_THREW`] when a `finally` threw, else [`RETURN_CLOSED`].
    pub(in crate::lower) fn build_gen_return(
        cx: &mut Cx<'_>,
        def: DefId,
        targs: &[TyId],
    ) -> vir::Function {
        let info = cx
            .async_info(def, targs)
            .unwrap_or_else(|| crate::lower::ice("generator state layout unavailable"));
        let name = cx.fn_def(def).name.clone();
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let how = lw.new_local(Ty::Ptr, Some("cx".into()));
        let tag = Place {
            local: st,
            proj: vec![Proj::Deref(Ty::Agg(info.state)), Proj::Field(0)],
        };
        let t = lw.rvalue_temp(Ty::U32, Rvalue::Use(Operand::Copy(tag.clone())));
        let running = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, t.clone(), cint(GEN_RUNNING, Ty::U32)),
        );
        let (yes, no) = (lw.new_block(), lw.new_block());
        lw.branch(running, yes, no);
        lw.switch_to(yes);
        lw.terminate(Terminator::Return(cint(RETURN_RUNNING, Ty::U32)));
        lw.switch_to(no);
        // A finished generator is closed already. Not polled: in a program that calls `throw()`,
        // `DROP_BIT | DONE` is `THROW_BIT | DONE`, whose case reports `GEN_REJECTED`, the same
        // number as `GEN_RETURNED`.
        let done = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, t.clone(), cint(DONE, Ty::U32)),
        );
        let (fin, open) = (lw.new_block(), lw.new_block());
        lw.branch(done, fin, open);
        lw.switch_to(fin);
        lw.terminate(Terminator::Return(cint(RETURN_CLOSED, Ty::U32)));
        lw.switch_to(open);
        let closing = lw.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(BinOp::BitOr, t, cint(DROP_BIT, Ty::U32)),
        );
        lw.assign(tag, Rvalue::Use(closing));
        let r = lw.temp(Ty::U32);
        let args = [st, how].map(|l| Operand::Copy(Place::local(l))).to_vec();
        lw.call(
            vir::Callee::Func(info.poll),
            args,
            Some(Place::local(r)),
            false,
        );
        let returned = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(r)),
                cint(GEN_RETURNED, Ty::U32),
            ),
        );
        let (ret, closed) = (lw.new_block(), lw.new_block());
        lw.branch(returned, ret, closed);
        lw.switch_to(ret);
        lw.terminate(Terminator::Return(cint(RETURN_RETURNED, Ty::U32)));
        lw.switch_to(closed);
        let threw = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(r)),
                cint(GEN_THREW, Ty::U32),
            ),
        );
        let (err, closed) = (lw.new_block(), lw.new_block());
        lw.branch(threw, err, closed);
        lw.switch_to(err);
        // Its drop has nobody to give the error to.
        let dropped = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(how)),
                cint(0, Ty::Ptr),
            ),
        );
        let (lost, given) = (lw.new_block(), lw.new_block());
        lw.branch(dropped, lost, given);
        lw.switch_to(lost);
        lw.drop_thrown(def, st);
        lw.goto(closed);
        lw.switch_to(given);
        lw.terminate(Terminator::Return(cint(RETURN_THREW, Ty::U32)));
        lw.switch_to(closed);
        lw.terminate(Terminator::Return(cint(RETURN_CLOSED, Ty::U32)));
        let sym = format!("{}$return", lw.cx.instance_symbol(&name, targs));
        lw.finish(sym, vec![Ty::Ptr; 2], Ty::U32)
    }
}
