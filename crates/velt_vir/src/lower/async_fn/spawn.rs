//! `spawn(p)` (https://veltlang.com/docs/reference/async/ "Tasks"). A direct call of a compiled async function
//! or an async closure literal (or one called at once) becomes a task from its initial state, with its arguments or
//! captures transferred (transfer.rs); a call through a function value, vtable or interface
//! passes the task copies. `spawn(c ? f(x) : g(y))` spawns the chosen call the same way, as
//! `c ? spawn(f(x)) : spawn(g(y))` would (#270). Any other promise — a stored one, already
//! started by this task — keeps running where it started, and its result is transferred where
//! it is produced (`schedTransfer`, #160), so the task's join handle delivers nothing
//! this task still references.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::job::Job;
use crate::lower::{cfunc, cint, FnLower, ScopeKind};
use crate::vir::{Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `spawn(p)`: a direct compiled call or async closure literal starts from an inline initial
    /// state (`schedSpawn`); any other promise is a heap future (`schedSpawnFut`).
    /// `detached`: the join handle is dropped at once (a `spawn(...)` statement), so the task's
    /// error is reported as uncaught. `handled`: the caller handles the task's error itself
    /// (`Intrinsic::SpawnHandled`), so a dropped handle drops it quietly. `worker`:
    /// `spawn(p, { worker })` pins the task to that worker (#211): evaluated after the task's
    /// arguments, right before the executor spawns it (`schedPinned`).
    pub(in crate::lower) fn spawn(
        &mut self,
        p: &hir::Expr,
        worker: Option<&hir::Expr>,
        ty: TyId,
        detached: bool,
        handled: bool,
    ) -> Operand {
        if let hir::ExprKind::If { cond, then, els } = &p.kind {
            return self.spawn_if(cond, [then, els], worker, ty, detached, handled);
        }
        // One in an argument of `p` has its own.
        let outer = self.start_going(p);
        let v = self.spawn_call(p, worker, ty, detached, handled);
        self.spawning.going = outer;
        v
    }

    fn spawn_call(
        &mut self,
        p: &hir::Expr,
        worker: Option<&hir::Expr>,
        ty: TyId,
        detached: bool,
        handled: bool,
    ) -> Operand {
        let pty = self.sub(ty);
        let slot = self.cx.promise_slot(pty);
        let st = self.cx.ty(slot);
        let rsize = cint(self.cx.size_align(st).0 as i128, Ty::U64);
        let res = self.cx.promise_result(pty);
        // An error that ends only the task leaves a detached task's wrapper (value.rs) no result to
        // drop: with one to drop, it keeps its slot (client_gone.rs).
        let detached = detached
            && !(self.cx.needs_drop(res)
                && (self.cx.promise_error(pty)).is_some_and(|e| self.cx.may_be_client_gone(e)));
        let rt = self.cx.ty(res);
        let wrapped_size = cint(self.cx.size_align(rt).0 as i128, Ty::U64);
        let started = match &p.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, targs),
                args,
            } if self.cx.is_async_fn(*d) => {
                let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
                if self.cx.async_info(*d, &targs).is_some() {
                    let state = self.state_from_call(*d, &targs, args);
                    state.map(|(info, s)| self.value_future(*d, &targs, &info, s, detached))
                } else {
                    None
                }
            }
            _ => match async_closure_literal(p) {
                Some(d) if self.cx.is_async_fn(d) => {
                    let targs = self.targs.clone();
                    let state = self.state_from_closure(d);
                    state.map(|(info, s)| self.value_future(d, &targs, &info, s, detached))
                }
                _ => None,
            },
        };
        // Of an async function that throws nothing, though a promise of its type may reject.
        let calm = match (&p.kind, async_closure_literal(p)) {
            (_, Some(d)) => {
                let targs = self.targs.clone();
                self.calm_fn(d, &targs)
            }
            (
                hir::ExprKind::Call {
                    callee: hir::Callee::Def(d, targs),
                    args,
                },
                None,
            ) => self.calm_callee(*d, targs, args),
            _ => false,
        };
        // Drops the task's result if nobody claims it (its join handle was dropped). A detached
        // task from an initial state reports its own error (value.rs) and leaves only `T`; any
        // other task leaves its slot, whose error is reported here like an unhandled rejection,
        // unless a combinator handled the handle (the runtime then drops it quietly) or the
        // spawn is `handled`.
        let result_drop = if detached && started.is_some() {
            self.result_drop_fn(res).unwrap_or_else(|| cint(0, Ty::Ptr))
        } else if calm {
            self.fulfilled_drop_fn(pty)
        } else if !handled {
            self.unclaimed_drop_fn(pty)
        } else {
            self.result_drop_fn(slot)
                .unwrap_or_else(|| cint(0, Ty::Ptr))
        };
        if let Some((poll, drop, s)) = started {
            let st = self.locals[s.0 as usize].ty;
            let (size, align) = self.cx.size_align(st);
            let a = self.addr(Place::local(s));
            let mut args = vec![
                cfunc(poll),
                cfunc(drop),
                a,
                cint(size as i128, Ty::U64),
                cint(align as i128, Ty::U64),
                if detached { wrapped_size } else { rsize },
                result_drop,
            ];
            // The result reaches the joining task: the task transfers it as it finishes, while
            // promises it started (which may still use the result's objects) are on its thread.
            if !detached && self.cx.root_transfers(slot) {
                let transfer = self.result_transfer(slot);
                args.push(transfer);
            }
            // The task may finish on another worker than its joiner's (pinned, or moved by the
            // placement policy), so its result is transferred as it finishes.
            self.pin(worker);
            // A result that can be an error keeps where it was thrown for the join (#4128).
            let rejects = !detached && !calm && self.cx.promise_error(pty).is_some();
            return self.sched_spawn(args, rejects, ty);
        }
        let fut = match self.kind(p.ty) {
            TyKind::Closure(_) | TyKind::FnPtr { .. } => {
                let v = self.call_indirect(p, &[], pty, false, true);
                let v = self.take_owned(v);
                self.start_staying(p, &v, pty);
                v
            }
            _ if dynamic_call(p) => {
                // The callee keeps a share of each argument: they are copies for the task,
                // whose other references are released before it starts (transfer.rs).
                self.push_scope(ScopeKind::Temps);
                self.spawning.transfer_call = true;
                let fut = self.take_promise(p);
                // The spawned call took the flag (call.rs `call_expr`); it must not leak to a
                // later call.
                debug_assert!(
                    !self.spawning.transfer_call,
                    "ICE: spawned call did not take transfer_call"
                );
                self.pop_scope();
                self.call_handed();
                self.start_staying(p, &fut, pty);
                fut
            }
            _ => match self.spawned_all(spawned(p), pty) {
                Some(fut) => fut,
                None => {
                    let fut = self.take_promise(p);
                    self.spawned_value(spawned(p), fut, pty)
                }
            },
        };
        if !self.dead() {
            self.transfer_result(fut.clone(), pty);
        }
        // A task polling the heap future on this worker, or on the worker it is pinned to.
        self.pin(worker);
        // A result that can be an error keeps where it was thrown for the join (#4128).
        let rejects = !detached && !calm && self.cx.promise_error(pty).is_some();
        self.sched_spawn_fut(fut, rsize, result_drop, rejects, ty)
    }

    /// `spawn(p, { worker })`: the next spawn on this thread pins its task to `worker` (the
    /// runtime checks the range).
    fn pin(&mut self, worker: Option<&hir::Expr>) {
        let Some(w) = worker else {
            return;
        };
        let v = self.expr(w);
        let from = self.vty(w.ty);
        let v = self.cast_to(v, from, Ty::I64);
        self.sched_job(Job::SpawnTarget, vec![v], None);
    }

    /// `spawn(c ? a : b)`: spawn the branch `c` picks (see module docs).
    fn spawn_if(
        &mut self,
        cond: &hir::Expr,
        branches: [&hir::Expr; 2],
        worker: Option<&hir::Expr>,
        ty: TyId,
        detached: bool,
        handled: bool,
    ) -> Operand {
        let c = self.expr(cond);
        let t = self.vty(ty);
        let res = self.temp(t);
        let (then_bb, else_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(c, then_bb, else_bb);
        for (bb, branch) in [then_bb, else_bb].into_iter().zip(branches) {
            self.switch_to(bb);
            self.push_scope(ScopeKind::Temps);
            let handle = self.spawn(spawned(branch), worker, ty, detached, handled);
            if let Operand::Copy(p) = &handle {
                self.take_temp(p);
            }
            self.assign(Place::local(res), Rvalue::Use(handle));
            self.pop_scope();
            self.goto(join);
        }
        self.switch_to(join);
        let ty = self.sub(ty);
        self.owned_result(Some(res), ty)
    }

    /// The promise value `fut` (of type `pty`) leaves this task: its result is transferred
    /// where it is produced (glue/transfer.rs).
    fn transfer_result(&mut self, fut: Operand, pty: TyId) {
        let slot = self.cx.promise_slot(pty);
        // A result with nothing counted has no glue (null): the runtime still hears of the
        // promise, which may be a holder of a shared one to hand over (#212).
        let g = match self.cx.root_holds_counted(slot) {
            true => self.result_transfer(slot),
            false => cint(0, Ty::Ptr),
        };
        self.sched_job(Job::FutTransfer, vec![fut, g], None);
    }
}

/// The promise expression a conditional branch spawns (a block holding only a value is that
/// value).
fn spawned(e: &hir::Expr) -> &hir::Expr {
    match &e.kind {
        hir::ExprKind::Block(b) if b.stmts.is_empty() => b.value.as_deref().map_or(e, spawned),
        _ => e,
    }
}

/// The async closure literal `spawn(p)` runs: `p` itself (`spawn(async () => …)`), or one
/// called at once without arguments (`spawn((async () => …)())`, the same task: its captures
/// are transferred, not copied through an environment).
fn async_closure_literal(p: &hir::Expr) -> Option<hir::DefId> {
    match &p.kind {
        hir::ExprKind::Closure(d) => Some(*d),
        hir::ExprKind::Call {
            callee: hir::Callee::Indirect(f),
            args,
        } if args.is_empty() => match spawned(f).kind {
            hir::ExprKind::Closure(d) => Some(d),
            _ => None,
        },
        _ => None,
    }
}

/// Is `p` a call through a function value, vtable or interface (borrow ABI, callee.rs)?
fn dynamic_call(p: &hir::Expr) -> bool {
    matches!(
        p.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Indirect(_)
                | hir::Callee::Virtual { .. }
                | hir::Callee::Dyn { .. },
            ..
        }
    )
}
