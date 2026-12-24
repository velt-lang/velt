//! Expression lowering. `expr` yields an operand (aggregates as a place: a local, a borrowed
//! param, a projection, or an owned temporary registered for dropping); `consume` additionally
//! takes ownership of the value for a store, return or owned argument.

use velt_sema::hir::{self, LocalId, TyId, UseMode};

use super::{cint, ice, unit, FnLower, Glue, ScopeKind, Work};
use crate::vir::{self, Const, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Evaluate an expression whose value will be *owned* by the consumer (not registered for
    /// dropping anywhere).
    pub(super) fn consume(&mut self, e: &hir::Expr) -> Operand {
        use hir::ExprKind as K;
        let read = std::mem::take(&mut self.read_copy);
        // An operand of type `never` (never_operand.rs): nothing is consumed.
        if !self.dead() && self.never_operand(e) {
            return unit();
        }
        if let K::Upcast(inner) = &e.kind {
            let (from, to) = (self.sub(inner.ty), self.sub(e.ty));
            // An interface upcast builds a new interface value, and an object type as one with
            // some of its fields a copy of them (`expr`, below).
            if self.upcast_slot(from, to).is_none()
                && !self.part_copy(from, to)
                && !self.callable_copy(from, to)
            {
                self.cx.note_proxy_cast(from, to);
                self.read_copy = read;
                return self.consume(inner);
            }
        }
        if let K::Downcast(inner) = &e.kind {
            self.read_copy = read;
            let v = self.consume(inner);
            let owned = matches!(inner.kind, K::Local(_, hir::UseMode::Move));
            return self.downcast_value(v, (inner.ty, e.ty), owned, true);
        }
        // What the branch moves (`l` of `x ?? d` on an `x` that is no view) is the consumer's: read
        // as a place, it would be shared, and the moved one never dropped (#6162).
        if let Some(b) = self.known_branch(e) {
            self.read_copy = read;
            return self.consume(b);
        }
        if let K::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::SharedRead),
            args,
        } = &e.kind
        {
            self.note_frozen_copy(e);
            return self.shared_read_owned(&args[0]);
        }
        // A frozen value or a part of one, consumed: other tasks still read it, so the consumer
        // gets a deep copy, read in place (frozen.rs).
        if self.frozen_root(e) {
            self.note_frozen_copy(e);
            let v = self.frozen_read(e);
            let ty = self.sub(e.ty);
            return self.clone_value(v, ty);
        }
        let v = self.expr(e);
        let named = !read && self.copies_place(e);
        if named {
            let ty = self.sub(e.ty);
            self.cx.note_tuple_copy(ty);
        }
        if self.dead() || !self.tracked(e.ty) {
            return v;
        }
        match &e.kind {
            K::Local(id, UseMode::Move) if self.info[id.0 as usize].droppable => v,
            // String literals are static (cap = 0): bitwise copies are free and never freed.
            K::Lit(_) => v,
            // Moved out of a place: `expr` already transferred (or re-registered) ownership.
            K::Field {
                mode: UseMode::Move,
                ..
            }
            | K::UnwrapSome(_, UseMode::Move)
            | K::UnwrapVariant {
                mode: UseMode::Move,
                ..
            } => match &v {
                Operand::Copy(p) if self.take_temp(&p.clone()) => v,
                // Out of a variable that only borrows its value (`const s = this.f`, narrowed):
                // nothing was transferred, so the consumer gets another reference (#1140).
                _ if self.borrowed_root(e) => {
                    let ty = self.sub(e.ty);
                    self.share_value_as(v, ty, !read)
                }
                _ => v,
            },
            _ => match &v {
                Operand::Copy(p) if self.take_temp(&p.clone()) => v,
                // A borrowed place used as an owned value: another reference to it (JS).
                _ => {
                    let ty = self.sub(e.ty);
                    self.share_value_as(v, ty, !read)
                }
            },
        }
    }

    /// `consume` for an owner that only reads the value: a tuple copied out of a place for it
    /// is not a second name for that tuple (boxing/tuples.rs). The owner is a destructuring
    /// pattern (its bindings are recorded as they bind, pattern.rs `bind_local`) or a `Copy`
    /// parameter (one the callee changes is recorded by the callee, abi.rs
    /// `copy_modified_param`; one it stores or returns, where it is consumed again).
    pub(super) fn consume_read(&mut self, e: &hir::Expr) -> Operand {
        self.read_copy = true;
        let v = self.consume(e);
        self.read_copy = false;
        v
    }

    /// Is the moved part `e` (`x.f`, `x!`, a narrowed member of `x`) rooted at a variable that
    /// does not own its value (a binding by reference, or a borrowed parameter)?
    fn borrowed_root(&self, e: &hir::Expr) -> bool {
        super::place::part_root(e).is_some_and(|id| {
            let info = &self.info[id.0 as usize];
            !info.droppable && info.vir.is_some()
        })
    }

    /// Deep copy of a value of concrete type `ty` into a fresh (unregistered) temporary.
    pub(super) fn clone_value(&mut self, v: Operand, ty: TyId) -> Operand {
        if !self.cx.needs_drop(ty) {
            return v;
        }
        let vt = self.cx.ty(ty);
        let src = self.operand_addr(v, vt);
        let out = self.temp(vt);
        let dst = self.addr(Place::local(out));
        match self.cx.kind(ty) {
            hir::TyKind::Str => self.str_clone_at(src, dst),
            _ => {
                let f = self.cx.func_direct(Work::Glue(Glue::Clone, ty), self.mode);
                self.call(vir::Callee::Func(f), vec![src, dst], None, false);
            }
        }
        Operand::Copy(Place::local(out))
    }

    pub(super) fn expr(&mut self, e: &hir::Expr) -> Operand {
        if self.dead() {
            return unit();
        }
        let prev = self.enter_span(e.span);
        let site = self.enter_site(e.span);
        // An operand of type `never` ends the expression (never_operand.rs).
        let clean = self.never_clean_added.len();
        let v = if self.never_operand_or_clean(e) {
            unit()
        } else if let Some(v) = self.never_receiver(e) {
            // A read through a value of type `never` (never_receiver.rs).
            v
        } else {
            self.expr_at(e)
        };
        self.forget_clean(clean);
        self.note_alloc_site(e);
        self.restore_loc(prev);
        self.cx.user_site = site;
        if cfg!(debug_assertions) {
            self.note_half(e.ty, &v);
        }
        v
    }

    /// `expr` once the location is set.
    fn expr_at(&mut self, e: &hir::Expr) -> Operand {
        use hir::ExprKind as K;
        match &e.kind {
            K::Lit(l) => self.lit(l, e.ty),
            K::Local(id, mode) => self.local_expr(*id, *mode),
            K::Unary { op, expr } => self.unary(*op, expr, e.ty),
            K::Binary { op, lhs, rhs } => {
                if let Some(v) = self.float_param_ordering(*op, lhs, rhs, e.ty) {
                    return v;
                }
                if let Some(v) = self.any_string_test(*op, lhs, rhs) {
                    return v;
                }
                let later = self.later_of(rhs);
                let l = self.expr_held(lhs, later);
                let r = self.expr(rhs);
                self.binop(*op, l, r, lhs.ty, e.ty)
            }
            K::Logical { op, lhs, rhs } => self.logical(*op, lhs, rhs),
            K::Assign { place, value } => {
                self.refuse_tuple_rest_write(place);
                self.with_view_writes(|lw| lw.assign_expr(place, value))
            }
            K::CompoundAssign { op, place, value } => {
                self.refuse_tuple_rest_write(place);
                self.with_view_writes(|lw| lw.compound_assign(*op, place, value))
            }
            K::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::SourceLocation),
                ..
            } => self.source_location(e.span),
            K::Call {
                callee: hir::Callee::Def(d, _),
                args,
            } if self.is_tla_marker(*d) => {
                self.tla_site = args.first().map(|a| a.span);
                unit()
            }
            K::Call { callee, args } => {
                // `super.m(args)` (`Program::super_calls`), taken by `call_def`.
                let sup = self.cx.hir.super_calls().contains(&e.span);
                let prev = std::mem::replace(&mut self.super_call, sup);
                let v = self.call_value(callee, args, e.ty);
                self.super_call = prev;
                v
            }
            K::Cast(inner) => self.cast_expr(inner, e.ty),
            K::If { cond, then, els } => match self.known_branch(e) {
                // Moved out of its variable: a value of its own, which whoever reads it drops.
                Some(b) if matches!(b.kind, K::Local(_, UseMode::Move)) && self.tracked(b.ty) => {
                    let v = self.consume(b);
                    let ty = self.sub(b.ty);
                    self.own_value(v, ty)
                }
                Some(b) => self.expr(b),
                None => self.if_expr(cond, then, els, e.ty),
            },
            K::Block(b) => self.block_expr(b, e.ty),
            _ => self.expr_m2(e),
        }
    }

    /// M2 expression kinds (objects, enums, arrays, closures, errors).
    fn expr_m2(&mut self, e: &hir::Expr) -> Operand {
        use hir::ExprKind as K;
        match &e.kind {
            K::Global(d) => self.global(*d),
            K::FnRef(d, targs) => self.fn_ref(*d, targs, e.ty),
            K::Field { base, index, mode } => self.field_expr(base, *index, *mode),
            K::Index { base, index, .. } => self.index_expr(base, index),
            K::AdtLit {
                fields,
                converted: c @ (hir::Conversion::Copy | hir::Conversion::ProxyOnly),
                spread,
                ..
            } => {
                let lit = (&fields[..], (e.span, spread.as_deref()));
                self.converted_lit(e.ty, lit, *c == hir::Conversion::ProxyOnly)
            }
            K::AdtLit { fields, spread, .. } => {
                self.adt_lit(e.ty, fields, (e.span, spread.as_deref()))
            }
            K::Variant { variant, args, .. } => self.variant(e.ty, *variant, args),
            K::ArrayLit(es) => self.array_lit(es, e.ty),
            // Evaluated as the `ArrayLit` it stands for (a module constant read where it is not
            // a table read, a local array): the same code.
            K::ConstArray(c) => self.array_lit(&c.exprs(e.span.file), e.ty),
            K::Tuple(es) => self.tuple(es, e.ty),
            K::Closure(d) => self.closure(*d, e.ty),
            K::Match { scrutinee, arms } => match self.instance_folded(scrutinee, arms) {
                Some(is) => Operand::Const(vir::Const::Bool(is), Ty::Bool),
                None => self.match_expr(scrutinee, arms, e.ty),
            },
            K::WrapSome(inner) => self.wrap_some(inner, e.ty),
            K::UnwrapSome(inner, mode) => self.unwrap_some(inner, *mode, e.ty),
            K::UnwrapVariant {
                expr,
                variant,
                mode,
            } => self.unwrap_variant(expr, *variant, *mode),
            K::New { args, .. } => self.new_object(e.ty, args),
            K::Upcast(inner) => {
                let (from, to) = (self.sub(inner.ty), self.sub(e.ty));
                // An object type as one with some of its fields (sema's `part_copy`, checked by
                // `object_copies`): a new object of those fields.
                // It is an owned temporary (`build_agg`), which `consume` takes over.
                if self.part_copy(from, to) || self.callable_copy(from, to) {
                    return self.spread_object(std::slice::from_ref(&**inner), e.ty);
                }
                if let Some(slot) = self.upcast_slot(from, to) {
                    let v = self.consume(inner);
                    return self.upcast_value(v, from, to, slot);
                }
                self.cx.note_proxy_cast(from, to);
                self.expr(inner)
            }
            K::Downcast(inner) => {
                let v = self.expr(inner);
                self.downcast_value(v, (inner.ty, e.ty), false, false)
            }
            K::ToDyn { expr, impl_index } => self.make_dyn(expr, *impl_index, e.ty),
            K::Throw(inner) => self.throw(inner),
            K::Await(inner) => self.await_expr(inner),
            k => ice(format_args!("unexpected expression {k:?}")),
        }
    }

    fn local_expr(&mut self, id: LocalId, mode: UseMode) -> Operand {
        if self.info[id.0 as usize].vir.is_none() {
            // A `never` local (a callback's parameter for the reason of a promise that never
            // rejects, #3924): no value the types allow reaches it, also where sema typed the
            // read as what it is converted to (`e as Error`). One from `any` may (`T | null` at
            // `T = never` holding an object, whose truthiness reads it): it stops, as a read
            // through one does (never_receiver.rs).
            let ty = self.info[id.0 as usize].ty;
            if matches!(self.cx.kind(ty), velt_sema::hir::TyKind::Never) {
                self.panic_msg("TypeError: a value of type `never` was read");
                self.terminate(vir::Terminator::Unreachable);
            }
            return unit();
        }
        let p = self.local_place(id);
        if mode == UseMode::Move {
            self.mark_moved(id);
        }
        Operand::Copy(p)
    }

    /// Module-level constant: its (constant) initializer is re-evaluated at each use. (An
    /// element, the length or an iteration of a table reads stored data instead, `table_read`.)
    fn global(&mut self, d: hir::DefId) -> Operand {
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            ice(format_args!("global reference to a non-global ({})", d.0))
        };
        if self.cx.hir.unchecked().contains(&d) {
            ice(format_args!(
                "`{}` was left unchecked: no checked code reaches it",
                g.name
            ));
        }
        self.cx.assert_live(d);
        if g.c_const.is_some() || g.c_global.is_some() {
            return self.c_value(d);
        }
        if let Some(slot) = self.slot_of(d) {
            // A module-level `let`: its slot, read in place (sema shares what it moves out).
            return Operand::Copy(self.module_slot(slot));
        }
        if let Some(p) = self.static_atomic(d) {
            return Operand::Copy(p);
        }
        let saved = std::mem::take(&mut self.targs);
        let v = self.consume(&g.init);
        self.targs = saved;
        // Its type as the initializer's value has it: anonymous object types canonical (a
        // `Rw<string>`'s `{ value: T }` at `string` is a written `{ value: string }`, #4728).
        let gty = self.cx.canon(g.ty);
        if !self.cx.tracked(gty) {
            return v;
        }
        let vt = self.cx.ty(gty);
        let t = self.copy_to_temp(v, vt);
        self.own_temp(t, gty);
        Operand::Copy(Place::local(t))
    }

    fn unary(&mut self, op: hir::UnOp, inner: &hir::Expr, ty: TyId) -> Operand {
        let t = self.vty(ty);
        // A negated literal of a storage float (`-1.5` as an `f16`): its bits, `-0` included.
        // Sema widens every other operand of `-` to `f32`.
        if let Some(h) = self.half_of(ty) {
            let f = match &inner.kind {
                hir::ExprKind::Lit(hir::Lit::Float(f)) if op == hir::UnOp::Neg => *f,
                hir::ExprKind::Lit(hir::Lit::Int(n)) if op == hir::UnOp::Neg => *n as f64,
                _ => super::ice("an operator on a storage float (sema widens its operands)"),
            };
            return super::half::half_lit(-f, h);
        }
        // Fold negative literals (sema encodes `-5` as `Neg(5)`).
        if op == hir::UnOp::Neg {
            match &inner.kind {
                hir::ExprKind::Lit(hir::Lit::Int(n)) if t.is_int() => {
                    return cint(super::operand::wrap_int(-(*n as i128), t), t)
                }
                hir::ExprKind::Lit(hir::Lit::Float(f)) => {
                    return Operand::Const(Const::Float(-f), t)
                }
                _ => {}
            }
        }
        let v = self.expr(inner);
        let op = match op {
            hir::UnOp::Neg => vir::UnOp::Neg,
            hir::UnOp::Not => vir::UnOp::Not,
            hir::UnOp::BitNot => vir::UnOp::BitNot,
        };
        self.rvalue_temp(t, Rvalue::Unary(op, v))
    }

    fn logical(&mut self, op: hir::LogicOp, lhs: &hir::Expr, rhs: &hir::Expr) -> Operand {
        // A constant operand (`holdsNull`) decides here: no blocks, and the operand
        // it skips is not lowered (std/prelude/map.velt keeps one shape of code per `V`).
        let and = op == hir::LogicOp::And;
        match (self.const_cond(lhs), self.const_cond(rhs)) {
            (Some(l), _) if l != and => return Operand::Const(vir::Const::Bool(l), Ty::Bool),
            (Some(_), _) => return self.expr(rhs),
            (None, Some(r)) if r == and => return self.expr(lhs),
            _ => {}
        }
        let l = self.expr(lhs);
        let res = self.temp(Ty::Bool);
        self.assign(Place::local(res), Rvalue::Use(l.clone()));
        let rhs_bb = self.new_block();
        let join = self.new_block();
        match op {
            hir::LogicOp::And => self.branch(l, rhs_bb, join),
            hir::LogicOp::Or => self.branch(l, join, rhs_bb),
        }
        self.switch_to(rhs_bb);
        self.push_scope(ScopeKind::Temps);
        let r = self.expr(rhs);
        self.assign(Place::local(res), Rvalue::Use(r));
        self.pop_scope();
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(res))
    }

    /// The value of a condition known per instantiation without running it: built from
    /// `holdsNull` and from CPU checks this build answers (cpu_checks.rs) with `!`, `&&` and
    /// `||` (std/prelude/map.velt). Other constant conditions are left to velt_opt, so their
    /// code keeps its shape.
    pub(super) fn const_cond(&mut self, e: &hir::Expr) -> Option<bool> {
        if let Some(fact) = self.cx.std_fact_of(e) {
            return Some(fact);
        }
        match &e.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::HoldsNull),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                Some(self.holds_nothing(t))
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::IsExactClass),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                (!self.cx.may_be_subclass(t)).then_some(true)
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::MayHoldPrimitive),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                Some(!self.cx.object_only(t))
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::HoldsDynamic),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                Some(self.cx.holds_dynamic(t))
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::HoldsString),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                Some(self.may_be_string(t))
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyIsPromise),
                args,
            } => self.promise_folded(args),
            hir::ExprKind::Match { scrutinee, arms } => self.instance_folded(scrutinee, arms),
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::HoldsDynamicOrClass),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                Some(self.cx.holds_dynamic_or_class(t))
            }
            // Nothing changes a frozen array: its methods are the plain loop, no count (frozen.rs).
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::MayAlias),
                args,
            } => self.frozen_root(args.first()?).then_some(false),
            // `recordShapedIs` outside the shaped types (record_shaped.rs): their records are
            // never shaped, and the shaped paths are not lowered.
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::RecordShapedIs),
                args,
            } => {
                let t = self.sub(args.first()?.ty);
                (!self.cx.record_shaped(t)).then_some(false)
            }
            hir::ExprKind::Unary {
                op: hir::UnOp::Not,
                expr,
            } => self.const_cond(expr).map(|v| !v),
            hir::ExprKind::Logical { op, lhs, rhs } => {
                let and = *op == hir::LogicOp::And;
                match self.const_cond(lhs)? {
                    l if l != and => Some(l),
                    _ => self.const_cond(rhs),
                }
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Def(d, targs),
                args,
            } if args.is_empty() && targs.is_empty() => self.cx.cpu_check(*d),
            _ => None,
        }
    }

    /// The test `g(x)` of a condition `g(x) && MayHoldPrimitive(x)` whose `MayHoldPrimitive`
    /// is `false` in this instantiation (sema `primitive_guard`).
    pub(super) fn ruled_out_guard<'e>(&mut self, cond: &'e hir::Expr) -> Option<&'e hir::Expr> {
        let hir::ExprKind::Logical {
            op: hir::LogicOp::And,
            lhs,
            rhs,
        } = &cond.kind
        else {
            return None;
        };
        let guard = matches!(
            rhs.kind,
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::MayHoldPrimitive),
                ..
            }
        );
        (guard && self.const_cond(rhs) == Some(false)).then_some(&**lhs)
    }

    /// Value-producing `if` (ternary): each branch stores its (owned) value into a join temp.
    fn if_expr(
        &mut self,
        cond: &hir::Expr,
        then: &hir::Expr,
        els: &hir::Expr,
        ty: TyId,
    ) -> Operand {
        // A condition known per instantiation (`const_cond`): only the branch it takes.
        if let Some(c) = self.const_cond(cond) {
            let t = self.vty(ty);
            let res = (t != Ty::Unit).then(|| self.temp(t));
            self.push_scope(ScopeKind::Temps);
            let v = self.consume(if c { then } else { els });
            if let Some(r) = res {
                self.assign(Place::local(r), Rvalue::Use(v));
            }
            self.pop_scope();
            let ty = self.sub(ty);
            return self.owned_result(res, ty);
        }
        let c = self.expr(cond);
        let t = self.vty(ty);
        let res = (t != Ty::Unit).then(|| self.temp(t));
        let then_bb = self.new_block();
        let else_bb = self.new_block();
        let join = self.new_block();
        self.branch(c, then_bb, else_bb);
        for (bb, branch) in [(then_bb, then), (else_bb, els)] {
            self.switch_to(bb);
            self.push_scope(ScopeKind::Temps);
            let v = self.consume(branch);
            if let Some(r) = res {
                self.assign(Place::local(r), Rvalue::Use(v));
            }
            self.pop_scope();
            self.goto(join);
        }
        self.switch_to(join);
        let ty = self.sub(ty);
        self.owned_result(res, ty)
    }

    /// Block expression (`x++`/`++x` encodings, match arms): its value outlives its scope.
    fn block_expr(&mut self, b: &hir::Block, ty: TyId) -> Operand {
        if let Some(v) = self.proxy_update_block(b) {
            return v;
        }
        self.note_scope_ends(b, false);
        self.push_scope(ScopeKind::Block);
        self.block_stmts(b);
        let t = self.vty(ty);
        let value = match &b.value {
            Some(v) if t != Ty::Unit => {
                self.note_block_share(v);
                Some(self.consume(v))
            }
            Some(v) => {
                self.expr_stmt(v);
                None
            }
            None => None,
        };
        // Copy a place value out before the block's scope drops/ends; constants need no copy.
        let res = match value {
            Some(op @ Operand::Copy(_)) => Some(self.copy_to_temp(op, t)),
            other => {
                self.pop_scope();
                return other.unwrap_or_else(unit);
            }
        };
        self.pop_scope();
        let ty = self.sub(ty);
        self.owned_result(res, ty)
    }

    /// The value `v` of a block, read out of a place that keeps it (`c ??= v` as a value), is a
    /// second name for what the place holds. A type with nothing to drop is copied without a
    /// share, so it is noted here (`N | null` with `N = { n: number }` is one counted object where
    /// the program compares it, #5602).
    fn note_block_share(&mut self, v: &hir::Expr) {
        if self.kept_after(v) {
            let ty = self.sub(v.ty);
            self.cx.note_share(ty);
        }
    }

    /// Is `v` read out of a field, an element or a variable that keeps its value? Also in a
    /// checked read, `match (c) { Some(p) => p, None => panic }`: what a closure captured is read
    /// so (#6036). A variable of the block itself gives its value away (`UseMode::Move`).
    fn kept_after(&self, v: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        let root = root_read(v);
        match &root.kind {
            K::Local(id, mode) => {
                matches!(mode, UseMode::Borrow | UseMode::BorrowMut)
                    || self.info[id.0 as usize].in_cell
            }
            K::Field { .. } | K::Index { .. } | K::Global(_) => true,
            K::Match { scrutinee, arms } => {
                let kept = self.kept_after(scrutinee);
                (arms.iter()).any(|a| match &root_read(&a.body).kind {
                    K::Local(..) => kept,
                    _ => self.kept_after(&a.body),
                })
            }
            K::If { then, els, .. } => self.kept_after(then) || self.kept_after(els),
            _ => false,
        }
    }

    /// A join/result temp: registered for dropping in the enclosing scope if it owns resources.
    pub(super) fn owned_result(&mut self, res: Option<vir::Local>, ty: TyId) -> Operand {
        match res {
            Some(r) => {
                self.own_temp(r, ty);
                Operand::Copy(Place::local(r))
            }
            None => unit(),
        }
    }

    /// A fresh owned temporary holding `v`, registered for dropping as concrete `ty`.
    pub(super) fn own_value(&mut self, v: Operand, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        if vt == Ty::Unit {
            return unit();
        }
        let t = self.copy_to_temp(v, vt);
        self.own_temp(t, ty);
        Operand::Copy(Place::local(t))
    }

    /// `e`'s value moved into a fresh owned temporary.
    pub(super) fn own_consumed(&mut self, e: &hir::Expr) -> Operand {
        let (v, t) = (self.consume(e), self.sub(e.ty));
        self.own_value(v, t)
    }

    /// Place of a local read in place-expression position (`x = …`, `x.f = …`).
    pub(super) fn local_target(&mut self, id: LocalId) -> Option<Place> {
        self.info[id.0 as usize].vir?;
        Some(self.local_place(id))
    }

    /// Place of an operand that must be a place (a diverging operand yields a dummy).
    pub(super) fn place_of(&mut self, v: Operand, ty: TyId) -> Place {
        let vt = self.cx.ty(ty);
        self.operand_place(v, vt)
    }

    /// Const `true`.
    pub(super) fn ctrue() -> Operand {
        Operand::Const(Const::Bool(true), Ty::Bool)
    }

    /// Assign `v` to `p` (skipped for Unit values).
    pub(super) fn store(&mut self, p: Place, v: Operand) {
        if !matches!(v, Operand::Const(Const::Unit, _)) {
            self.assign(p, Rvalue::Use(v));
        }
    }
}

impl FnLower<'_, '_> {
    /// Is `e` an `Upcast` that copies an object type's fields into a new object of the
    /// target type (`part_copy`): a fresh owned temporary, not a place rooted in its operand?
    pub(super) fn part_copy_upcast(&mut self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Upcast(inner) = &e.kind else {
            return false;
        };
        let (from, to) = (self.sub(inner.ty), self.sub(e.ty));
        self.part_copy(from, to) || self.callable_copy(from, to)
    }

    /// Is the `Upcast` of a `from` to a `to` a function with properties seen as one whose call
    /// can't be made (`callable_retyped`) that is built as a new value? Both types are counted
    /// boxes once the program has been lowered with the view (it notes both as shared, so the
    /// next pass boxes them): then the view is the same box, the one object, as sema promises
    /// (`===` holds, property writes are shared). Until then the value is built from the same
    /// fields.
    pub(super) fn callable_copy(&mut self, from: TyId, to: TyId) -> bool {
        if !self.callable_retyped(from, to) {
            return false;
        }
        // Counted boxes, whatever else the program does with either type: a box is the
        // object's identity, which `===` compares (an identity fact boxes a type that is only
        // copied, `note_identity`).
        self.cx.note_share(from);
        self.cx.note_share(to);
        self.cx.note_identity(from);
        self.cx.note_identity(to);
        !(self.cx.boxed(from) && self.cx.boxed(to))
    }

    /// Is the `Upcast` of a `from` to a `to` a function with properties seen as one whose call
    /// can't be made (sema's `never_call`): two callable object types of one layout, the same
    /// fields in order, of different defs? Its value is built as a `to` from the same fields.
    pub(super) fn callable_retyped(&mut self, from: TyId, to: TyId) -> bool {
        let (hir::TyKind::Adt(a, _), hir::TyKind::Adt(b, _)) =
            (self.cx.kind(from), self.cx.kind(to))
        else {
            return false;
        };
        if a == b {
            return false;
        }
        let (hir::Def::Adt(da), hir::Def::Adt(db)) = (self.cx.hir.def(a), self.cx.hir.def(b))
        else {
            return false;
        };
        let call = |d: &hir::AdtDef| d.fields.first().is_some_and(|f| f.name == "#call");
        let same_names = call(da)
            && call(db)
            && da.fields.len() == db.fields.len()
            && da
                .fields
                .iter()
                .zip(&db.fields)
                .all(|(f, g)| f.name == g.name);
        // Only a view: the target's call takes only `never` (sema's `never_call`).
        same_names && self.call_takes_only_never(to)
    }

    /// Does callable object type `t`'s call (its first field, a function type) take only
    /// `never`?
    fn call_takes_only_never(&mut self, t: TyId) -> bool {
        let Some(&f) = self.cx.adt_field_tys(t).first() else {
            return false;
        };
        match self.cx.kind(f).clone() {
            hir::TyKind::FnPtr { params, .. } => {
                !params.is_empty()
                    && params
                        .iter()
                        .all(|&p| matches!(self.cx.kind(p), hir::TyKind::Never))
            }
            _ => false,
        }
    }

    /// Is the `Upcast` of a `from` to a `to` a copy of some of `from`'s fields (both object
    /// types, `to` with fewer fields; sema accepted it as such, `generic_spread::part_copy`)?
    /// Two forms of one layout are the same value.
    pub(super) fn part_copy(&mut self, from: TyId, to: TyId) -> bool {
        let (hir::TyKind::Adt(a, _), hir::TyKind::Adt(b, _)) =
            (self.cx.kind(from), self.cx.kind(to))
        else {
            return false;
        };
        if a == b || self.cx.is_class(from) || self.cx.is_class(to) {
            return false;
        }
        let (hir::Def::Adt(da), hir::Def::Adt(db)) = (self.cx.hir.def(a), self.cx.hir.def(b))
        else {
            return false;
        };
        if da.fields.len() <= db.fields.len() {
            return false;
        }
        db.fields
            .iter()
            .all(|f| da.fields.iter().any(|g| g.name == f.name))
    }
}

/// `e` without the casts and unwraps around the place it reads.
fn root_read(e: &hir::Expr) -> &hir::Expr {
    use hir::ExprKind as K;
    match &e.kind {
        K::UnwrapSome(x, _)
        | K::UnwrapVariant { expr: x, .. }
        | K::Cast(x)
        | K::Upcast(x)
        | K::Downcast(x) => root_read(x),
        _ => e,
    }
}
