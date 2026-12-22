//! A promise returned inside a union (`R | Promise<R, E>`: the result of a sync-or-async
//! callback). A function whose body is only an expression building such a union from a call of
//! an async function or a function value (`(p…) => f(p…)`: velt_sema's `fn_widen` adapter, made
//! where an async function is passed as a `(…) => R | Promise<R, E>`) returns that call's
//! promise unstarted, as the call itself would (start.rs). Its caller starts it unless it awaits
//! the call right away (the `match` velt_sema's `await_union_with` makes of `await f()`): a call
//! whose result is such a union starts the promise member when the value is kept
//! (`start_union_promises`). So `await handler(req)` polls the handler's promise from its start,
//! as `await` of a promise-returning call does, instead of starting a node and adopting it, and a
//! union kept as a value holds a promise that runs at once, as in JavaScript. Starting is a no-op
//! for a promise started already (one a function body kept before returning it).
//!
//! Only an expression body: with statements before it, a `finally`, a `using` or a later
//! statement could run between the call and the return, and the call's first run would move
//! after it.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::job::Job;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Whether `v`, the whole body of a synchronous function, is a union built from a call of an
    /// async function or a function value whose promise can stay unstarted (module docs).
    pub(in crate::lower) fn lazy_union_body(&mut self, v: &hir::Expr) -> bool {
        let hir::ExprKind::Variant { args, .. } = &v.kind else {
            return false;
        };
        let [a] = args.as_slice() else {
            return false;
        };
        let t = self.sub(v.ty);
        if !self.cx.is_union(t) {
            return false;
        }
        match &a.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => self.cx.is_async_fn(*d),
            hir::ExprKind::Call {
                callee: hir::Callee::Indirect(_),
                ..
            } => {
                let at = self.sub(a.ty);
                self.is_promise_ty(at)
            }
            _ => false,
        }
    }

    /// Whether `t` is a promise type (a placeholder whose representative is not known: no).
    pub(in crate::lower) fn is_promise_ty(&mut self, t: TyId) -> bool {
        let r = self.cx.ph_rep(t);
        !self.cx.is_ph(r) && matches!(self.cx.raw_kind(r), TyKind::Promise(..))
    }

    /// Whether union type `t` has a promise member.
    fn union_holds_promise(&mut self, t: TyId) -> bool {
        let r = self.cx.ph_rep(t);
        if self.cx.is_ph(r) || !self.cx.is_union(r) {
            return false;
        }
        let members = self.union_members(r);
        members.into_iter().any(|m| self.is_promise_ty(m))
    }

    /// A call's result `v` of union type `t`, kept as a value: its promise member, if it holds
    /// one, is started (module docs).
    pub(in crate::lower) fn start_union_promises(&mut self, v: &Operand, t: TyId) {
        // A program that never makes a promise has no executor to start one with: its union's
        // promise member is never the one it holds.
        if !self
            .cx
            .std_hook_callable(velt_common::std_hook!(sched_start))
            || !self.union_holds_promise(t)
        {
            return;
        }
        let t = self.cx.ph_rep(t);
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let place = self.place_of(v.clone(), t);
        for i in 0..n {
            let tys = self.cx.variant_tys(t, i);
            let [m] = tys.as_slice() else {
                continue;
            };
            let m = *m;
            if !self.is_promise_ty(m) {
                continue;
            }
            let view = self.cx.view(t, i);
            let vp = proj(&place, Proj::Cast(view));
            let tag = Operand::Copy(proj(&vp, Proj::Field(0)));
            let is = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, tag, cint(i as i128, Ty::U32)),
            );
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(is, yes, next);
            self.switch_to(yes);
            let f = Operand::Copy(proj(&vp, Proj::Field(1)));
            self.start_promise(&f, m);
            self.goto(next);
            self.switch_to(next);
        }
    }

    /// The promise `v` of type `t`, kept as a value, is started: a no-op for one started already,
    /// and for a `t` that is no promise.
    pub(in crate::lower) fn start_promise(&mut self, v: &Operand, t: TyId) {
        // Without an executor no promise is ever made.
        if !(self.cx).std_hook_callable(velt_common::std_hook!(sched_start))
            || !self.is_promise_ty(t)
        {
            return;
        }
        let drop = self.unclaimed_drop_fn(t);
        let start = match self.cx.promise_error(t) {
            Some(_) => Job::FutStartRejecting,
            None => Job::FutStart,
        };
        self.sched_job(start, vec![v.clone(), drop], None);
    }

    /// Whether `match scrutinee { arms }` is velt_sema's `await` of a union holding a promise
    /// (`await_union_with`): the scrutinee a call, and an arm that awaits what it binds. Its call
    /// is lowered as awaited right away (`lazy_call`).
    pub(in crate::lower) fn awaits_union_call(
        &mut self,
        scrutinee: &hir::Expr,
        arms: &[hir::Arm],
    ) -> bool {
        if !matches!(scrutinee.kind, hir::ExprKind::Call { .. }) {
            return false;
        }
        let t = self.sub(scrutinee.ty);
        if !self.union_holds_promise(t) {
            return false;
        }
        arms.iter().any(|a| awaits_binding(&a.body))
    }
}

/// `body` is `await b` of a local (through the blocks and conversions `await_union_with` wraps
/// it in).
fn awaits_binding(body: &hir::Expr) -> bool {
    match &body.kind {
        hir::ExprKind::Await(inner) => matches!(inner.kind, hir::ExprKind::Local(..)),
        hir::ExprKind::Block(b) => match (&b.stmts[..], &b.value) {
            ([], Some(v)) => awaits_binding(v),
            ([s], None) => match &s.kind {
                hir::StmtKind::Expr(e) => awaits_binding(e),
                _ => false,
            },
            ([s], Some(v)) if matches!(v.kind, hir::ExprKind::Lit(hir::Lit::Null)) => {
                match &s.kind {
                    hir::StmtKind::Expr(e) => awaits_binding(e),
                    _ => false,
                }
            }
            _ => false,
        },
        hir::ExprKind::Variant { args, .. } if args.len() == 1 => awaits_binding(&args[0]),
        hir::ExprKind::WrapSome(inner) => awaits_binding(inner),
        _ => false,
    }
}
