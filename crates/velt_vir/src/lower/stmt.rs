//! Statement lowering: blocks, `let`, `return`, `if`, `while` (with `step`) and labeled
//! `break`/`continue`, each emitting the cleanup of the scopes it leaves. Destructuring `let`
//! and `for…of` live in matching.rs and for_of.rs, `try` in errors.rs.

use velt_sema::hir::{self, LocalId, TyKind};

use super::drops::Carried;
use super::error_exits::ExitTo;
use super::operand::proj;
use super::{cint, ice, unit, FnLower, LkMode, ScopeKind};
use crate::vir::{BlockId, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    pub(super) fn block(&mut self, b: &hir::Block) {
        self.note_scope_ends(b, false);
        self.push_scope(ScopeKind::Block);
        self.block_stmts(b);
        if let Some(v) = &b.value {
            self.expr_stmt(v);
        }
        self.pop_scope();
    }

    /// Evaluate for side effects; owned temporaries (including an unused owned result) are dropped.
    pub(super) fn expr_stmt(&mut self, e: &hir::Expr) {
        self.push_scope(ScopeKind::Temps);
        match &e.kind {
            // A spawned task nobody can await: its error is reported as uncaught.
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Spawn),
                args,
            } if matches!(args.len(), 1 | 2) => {
                self.spawn(&args[0], args.get(1), e.ty, true, false);
            }
            _ => {
                self.expr(e);
            }
        }
        self.pop_scope();
    }

    pub(super) fn stmt(&mut self, s: &hir::Stmt) {
        if self.dead() {
            return;
        }
        let _here = velt_common::ice::at(s.span);
        let prev = self.enter_span(s.span);
        self.stmt_at(s);
        self.restore_loc(prev);
    }

    /// `stmt` once the location is set.
    fn stmt_at(&mut self, s: &hir::Stmt) {
        use hir::StmtKind as S;
        match &s.kind {
            S::Let { local, init } => {
                self.let_stmt(*local, init.as_ref());
                if init.is_some() {
                    self.test_once(*local);
                }
            }
            S::LetPat { pat, init } => self.let_pat(pat, init),
            S::Expr(e) => {
                self.check_void_read(e);
                self.expr_stmt(e)
            }
            S::Return(e) => self.return_stmt(e.as_ref()),
            S::If { cond, then, els } => self.if_stmt(cond, then, els.as_ref()),
            S::While {
                label,
                cond,
                body,
                step,
            } => {
                let cells = self.head_cells(s.span);
                self.closing_loop(cond, |lw| {
                    lw.while_stmt(label, cond, (body, step.as_ref()), cells)
                })
            }
            S::ForOf {
                label,
                binding,
                iter,
                body,
                consume,
                share_elems,
                elems_stay,
            } => self.for_of(
                label,
                binding,
                iter,
                body,
                *consume,
                (*share_elems, *elems_stay),
            ),
            S::Try {
                body,
                catch,
                finally,
            } => self.try_stmt(body, catch.as_ref(), finally.as_ref()),
            S::Break(label) => {
                let (depth, brk, _) = self.find_loop(label);
                self.jump_out(depth + 1, brk);
            }
            S::Continue(label) => {
                let (depth, _, cont) = self.find_loop(label);
                self.jump_out(depth + 1, cont);
            }
            S::Block(b) => {
                let head = velt_sema::for_head::for_head(b);
                let heads = self.for_heads.len();
                self.for_heads.extend(head);
                self.block(b);
                self.for_heads.truncate(heads);
            }
        }
    }

    fn let_stmt(&mut self, local: LocalId, init: Option<&hir::Expr>) {
        if let Some(e) = init {
            self.note_let_deref(local, e);
            self.note_const_closure(local, e);
            self.note_origin(local, e);
        }
        // In a `read` callback, a variable bound to what the caller's captured variable holds
        // (`const old = out`) and never given another value holds an object the caller made:
        // dropped by the counts outside read mode, as the variable's own old value is when it is
        // overwritten (drops.rs `drop_old`), its parts with it (#3126). Only for a type outside
        // the lock set, whose binding counted it (rc.rs `retain_of`): a lock-set object of the
        // caller's is held uncounted in read mode, and dropped so.
        let counted = init
            .map(|e| self.sub(e.ty))
            .filter(|&t| !self.cx.lock_counted(t));
        if let (Some(mut e), Some(_)) = (init, counted) {
            // Through a share (`const old = out` reads `out` shared).
            while let hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } = &e.kind
            {
                match args.as_slice() {
                    [a] => e = a,
                    _ => break,
                }
            }
            if self.mode == LkMode::Read
                && self.own_captures
                && self.captured_root(e)
                && !self.body_changes(local)
            {
                self.caller_bound.insert(local);
            }
        }
        if self.init_local(local) {
            self.declare_init_local(local, init);
        }
        if init.is_some_and(|e| self.let_held_source(local, e) || self.let_spread_source(local, e))
        {
            return;
        }
        self.let_value(local, init);
    }

    /// The storage of `let local = init` and its value.
    pub(super) fn let_value(&mut self, local: LocalId, init: Option<&hir::Expr>) {
        if let Some(place) = init.and_then(|e| self.lent_read(local, e)) {
            return self.lend(local, place);
        }
        if init.is_some_and(|e| self.lent_text(local, e)) {
            return;
        }
        if let Some(bare) = self.info[local.0 as usize].cursor {
            if let Some(e) = init {
                self.cursor_store(local, e, bare, false);
            }
            // A cursor that counts (not a plain pointer, or a program with proxies) holds what
            // it was given: dropped with its scope like any local (`lang/undefined_loose_eq`).
            if !bare {
                self.own_let(local, init);
            }
            return;
        }
        if self.info[local.0 as usize].weak.is_some() {
            if !self.weak_let(local, init) {
                self.own_let(local, init);
            }
            return;
        }
        // A member only ever called: never made (frame_envs.rs).
        if self.self_env.is_some() && self.direct_siblings.contains_key(&local) {
            return;
        }
        if let Some(
            e @ hir::Expr {
                kind:
                    hir::ExprKind::Call {
                        callee: hir::Callee::Intrinsic(hir::Intrinsic::GeneratorEmbed),
                        ..
                    },
                ..
            },
        ) = init
        {
            if self.let_generator(local, e) {
                return self.own_let(local, init);
            }
        }
        let cell = self.info[local.0 as usize].cell;
        let owned = cell && self.let_cell(local, init);
        if let (false, Some(e)) = (cell, init) {
            let pat = hir::Pat {
                kind: hir::PatKind::Binding(local, hir::UseMode::Move),
                ty: e.ty,
                span: e.span,
            };
            if self.frozen_map_entry(&pat, e) {
                return;
            }
        }
        let read = init
            .filter(|_| !cell && self.map_hold(local))
            .and_then(|e| self.frozen_share(e));
        if let Some(read) = read {
            // A map loop's hidden local holding a share of a frozen map only to keep it alive
            // (sema for_map.rs): nothing changes a frozen value, so the local borrows it,
            // frozen too, and has nothing to drop, where a share would be a copy. Its temps
            // (the retained `shared` box, when the body may give the handle another box) belong
            // to the loop's block, so the box lives as long as the loop reads it.
            let v = self.frozen_read(read);
            if let Some(l) = self.info[local.0 as usize].vir {
                self.store(Place::local(l), v);
            }
            self.frozen.insert(local);
            return;
        }
        if let Some(e) = init {
            self.push_scope(ScopeKind::Temps);
            let v = self.consume(e);
            if let Some(l) = self.info[local.0 as usize].vir {
                match cell {
                    true => {
                        let p = self.local_place(local);
                        self.store(p, v);
                    }
                    false => {
                        self.store(Place::local(l), v);
                        let held = &self.info[local.0 as usize];
                        if held.fixed {
                            self.note_plain_tuple(l, e, held.ty);
                        }
                    }
                }
            }
            self.pop_scope();
        }
        if !owned {
            self.own_let(local, init);
        }
    }

    /// The new cell of `let local = init`, a captured variable, made before `init` runs (a closure
    /// in it may capture the variable). The scope owns it from here on where `init` may leave by an
    /// error: the cell holds a zero value until then, which drops as nothing. Whether it does.
    pub(super) fn let_cell(&mut self, local: LocalId, init: Option<&hir::Expr>) -> bool {
        if self.dead() {
            return false;
        }
        self.new_cell(local);
        if init.is_some() {
            self.own_let(local, init);
        }
        init.is_some()
    }

    /// After `let local = init`: the scope owns the value (when it needs dropping).
    fn own_let(&mut self, local: LocalId, init: Option<&hir::Expr>) {
        if self.info[local.0 as usize].droppable && !self.dead() {
            match init {
                Some(_) => self.mark_init(local),
                None => self.mark_uninit(local),
            }
            self.register_local_drop(local);
        }
    }

    /// Leaves the scopes from `depth` on for block `to`.
    fn jump_out(&mut self, depth: usize, to: BlockId) {
        if !self.finally_exit(depth, ExitTo::Block(to), None) {
            self.emit_drops_from(depth);
            self.goto(to);
        }
    }

    fn return_stmt(&mut self, e: Option<&hir::Expr>) {
        self.push_scope(ScopeKind::Temps);
        let v = e
            .map(|e| {
                // A call's promise returned unstarted (async_fn/lazy_return.rs).
                self.lazy_call |= self.lazy_return(e);
                self.pass_ask(e);
                let v = self.returned_value(e);
                // Not taken in dead code (`expr`): it must not reach a later call.
                self.lazy_call = false;
                self.mark_returned(e, &v);
                v
            })
            .filter(|v| !matches!(v, Operand::Const(Const::Unit, _)));
        self.emit_return(v);
        self.pop_scope();
    }

    /// Store the result (through the out-pointer for aggregates; as `Ok` for throwing
    /// functions), run every scope's cleanup, return.
    pub(super) fn emit_return(&mut self, v: Option<Operand>) {
        let mut carried = None;
        let finally = self.exit_runs_finally(0);
        // A type of one value (`"a"`) has no place in a result.
        let v = match (self.throws, self.ret_ty) {
            (Some(_), Some(t)) if self.cx.is_unit(t) => None,
            _ => v,
        };
        let ret_op = match self.out_ptr {
            Some(_) => {
                let mut tag = None;
                if let Some(e) = self.throws {
                    let ret = self.ret_ty.unwrap_or_else(|| ice("ret"));
                    let r = self.cx.intern(TyKind::Result(ret, e));
                    let rv = self.cx.ty(r);
                    let out = self.out_ptr.unwrap_or_else(|| ice("out"));
                    let base = proj(&Place::local(out), Proj::Deref(rv));
                    let at = proj(&base, Proj::Field(0));
                    self.assign(at.clone(), Rvalue::Use(cint(0, crate::vir::Ty::U8)));
                    tag = Some((at, 0));
                }
                let stored = v.is_some();
                if let Some(v) = v {
                    let p = self.out_place();
                    self.store(p, v);
                }
                if finally && (stored || tag.is_some()) {
                    let ty = match stored {
                        true => self.ret_ty.unwrap_or_else(|| ice("ret")),
                        false => self.cx.intern(TyKind::Unit),
                    };
                    carried = Some(Carried {
                        place: self.out_place(),
                        ty,
                        tag,
                        error: false,
                    });
                }
                unit()
            }
            None => match v {
                Some(Operand::Copy(p)) if !p.proj.is_empty() => self.read_now(p),
                v => v.unwrap_or_else(unit),
            },
        };
        let ret_op = match (&ret_op, self.ret_ty) {
            (Operand::Copy(_), Some(ty)) if finally => {
                // In a place of its own: a `finally` block may change the one it was read from.
                let vt = self.cx.ty(ty);
                let place = self.exit_value(ret_op, vt);
                carried = Some(Carried {
                    place: place.clone(),
                    ty,
                    tag: None,
                    error: false,
                });
                Operand::Copy(place)
            }
            _ => ret_op,
        };
        if self.finally_exit(0, ExitTo::Return(ret_op.clone()), carried.as_ref()) {
            return;
        }
        self.emit_exit(0, carried);
        self.exit_return(ret_op);
    }

    /// Copy the returned place into a temporary before the cleanup runs: a projection can point
    /// into a value that cleanup frees (`return dp[0]` reads `dp`'s buffer), so reading it in the
    /// `return` terminator would read freed memory.
    fn read_now(&mut self, p: Place) -> Operand {
        let ret = self
            .ret_ty
            .unwrap_or_else(|| ice("a returned place without a return type"));
        let ty = self.cx.ty(ret);
        // A type of one value (`"a"` of an `"a"[]`) has nothing to read.
        if ty == crate::vir::Ty::Unit {
            return unit();
        }
        let t = self.temp(ty);
        self.assign(Place::local(t), Rvalue::Use(Operand::Copy(p)));
        Operand::Copy(Place::local(t))
    }

    /// The function's final `return` terminator (after the result is stored and scopes are
    /// cleaned up). A poll function marks its state finished and reports READY instead.
    pub(super) fn exit_return(&mut self, op: Operand) {
        if self.asyncx.is_some() {
            self.finish_poll();
        } else if let Some(slot) = self.reg_slot {
            if self.throws.is_some() {
                return self.terminate(Terminator::Return(Operand::Copy(Place::local(slot))));
            }
            // A `struct` returned in a register: the `V128` of the slot it was written to, read
            // through the pointer it was written through (a place of another layout).
            let out = self
                .out_ptr
                .unwrap_or_else(|| ice("register result without its slot"));
            let p = Place {
                local: out,
                proj: vec![Proj::Deref(crate::vir::Ty::V128)],
            };
            let v = self.rvalue_temp(crate::vir::Ty::V128, Rvalue::Use(Operand::Copy(p)));
            self.terminate(Terminator::Return(v));
        } else {
            self.terminate(Terminator::Return(op));
        }
    }

    fn if_stmt(&mut self, cond: &hir::Expr, then: &hir::Block, els: Option<&hir::Block>) {
        // A condition known per instantiation (`holdsNull`, expr.rs `const_cond`):
        // only the branch it takes is lowered.
        if let Some(c) = self.const_cond(cond) {
            match (c, els) {
                (true, _) => self.block(then),
                (false, Some(els)) => self.block(els),
                (false, None) => {}
            }
            return;
        }
        if let Some((test, t)) = self.ruled_out_guard(cond) {
            // `g(x) && MayHoldPrimitive(x)` with `x` an object here (hir_encodings.md "Type
            // predicates on a type parameter"): `g(x)` still runs, and only the `else` does.
            self.push_scope(ScopeKind::Temps);
            let c = self.expr(test);
            let c = self.pop_temps(c, Ty::Bool);
            let fail = self.new_block();
            let join = self.new_block();
            self.branch(c, fail, join);
            self.switch_to(fail);
            let msg = self.ruled_out_message(test, t);
            self.panic_msg(&msg);
            self.goto(join);
            self.switch_to(join);
            if let Some(els) = els {
                self.block(els);
            }
            return;
        }
        self.push_scope(ScopeKind::Temps);
        let c = self.expr(cond);
        let c = self.pop_temps(c, Ty::Bool);
        let then_bb = self.new_block();
        let join = self.new_block();
        let else_bb = if els.is_some() {
            self.new_block()
        } else {
            join
        };
        self.branch(c, then_bb, else_bb);
        self.switch_to(then_bb);
        self.block(then);
        self.goto(join);
        if let Some(els) = els {
            self.switch_to(else_bb);
            self.block(els);
            self.goto(join);
        }
        self.switch_to(join);
    }

    fn while_stmt(
        &mut self,
        label: &Option<String>,
        cond: &hir::Expr,
        (body, step): (&hir::Block, Option<&hir::Expr>),
        (cells, at_first): (Vec<LocalId>, bool),
    ) {
        if at_first {
            self.renew_cells(&cells);
        }
        let first = self.loop_start();
        let cond_bb = self.new_block();
        let body_bb = self.new_block();
        let step_bb = if step.is_some() || !cells.is_empty() {
            self.new_block()
        } else {
            cond_bb
        };
        let exit = self.new_block();
        self.goto(cond_bb);
        self.switch_to(cond_bb);
        self.push_scope(ScopeKind::Temps);
        self.loop_conds += 1;
        let c = self.expr(cond);
        self.loop_conds -= 1;
        let c = self.pop_temps(c, Ty::Bool);
        self.branch(c, body_bb, exit);
        self.switch_to(body_bb);
        // The loop scope also covers `step`: sema's do-while encoding puts `if (!c) break;` into
        // the step, and that break targets this loop.
        self.push_scope(ScopeKind::Loop {
            label: label.clone(),
            brk: exit,
            cont: step_bb,
        });
        self.block(body);
        self.goto(step_bb);
        if step_bb != cond_bb {
            self.switch_to(step_bb);
            self.renew_cells(&cells);
            if let Some(st) = step {
                self.expr_stmt(st);
            }
            self.goto(cond_bb);
        }
        self.pop_scope();
        self.note_loop(cond_bb, first);
        self.switch_to(exit);
    }

    /// (scope index, break target, continue target) of the innermost matching loop.
    pub(super) fn find_loop(&self, label: &Option<String>) -> (usize, BlockId, BlockId) {
        // In a `finally` block on the edge that leaves a loop, that loop is still open, but no
        // longer around the code (`left_by_edge`).
        let inside = self.scopes.iter().enumerate().rev();
        for (i, s) in inside.filter(|(i, _)| !self.left_by_edge(*i)) {
            if let ScopeKind::Loop {
                label: l,
                brk,
                cont,
            } = &s.kind
            {
                if label.is_none() || l == label {
                    return (i, *brk, *cont);
                }
            }
        }
        ice(format_args!("break/continue target {label:?} not found"))
    }
}
