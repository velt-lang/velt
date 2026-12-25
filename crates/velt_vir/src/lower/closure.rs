//! Closures. A function value is `{ code, env }`; `code` takes `env` as a hidden first param.
//! The environment is `{ drop: ptr, clone: ptr, transfer: ptr, captures… }` (layout.rs; the
//! transfer entry makes it safe for another thread, glue/transfer.rs): Borrow/BorrowMut
//! captures store a pointer to the captured variable, Copy/Owned captures store the value (Owned
//! ones move it in). Environments of closures that borrow (non-escaping) live in the creating
//! function's frame with null drop/clone, and so do those of closure literals passed directly
//! as a borrowed argument without owned captures (their clone function makes a heap copy),
//! and so do those of closures only ever called in the function creating them
//! (frame_envs.rs), whose owned captures a frame drop function releases with the closure value;
//! all others are counted heap boxes owning their captures (semantics stage 2: copies of a
//! function value share its env), released through the drop function in the header and deep
//! copied by the clone function. Closures without captures and named
//! functions have a null env and an env-ignoring thunk as `code` (glue/thunk.rs); in a program
//! that compares function values, a closure without captures gets an empty env all the same,
//! as the identity of that evaluation (`identity_closure`).

use velt_sema::hir::{self, DefId, FnDef, PassMode, TyId, TyKind};

use super::cells::CellCheck;
use super::operand::proj;
use super::record::Say as _;
use super::whole::Whole;
use super::{cfunc, cint, FnLower, LInfo, LState, LkMode, ThunkKind, Work};
use crate::vir::{BinOp, Function, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Header fields of a closure environment in front of its captures: drop, clone and transfer
/// entries (module docs).
pub(super) const ENV_HEADER: u32 = 3;

pub(super) mod fn_wrappers;
mod kept_copy;
mod rest_unwrap;

impl super::Cx<'_> {
    /// Heap env unless the closure borrows a variable without owning any capture.
    pub(super) fn closure_env_is_heap(&self, def: DefId) -> bool {
        let caps = &self.fn_def(def).captures;
        let borrows = caps
            .iter()
            .any(|c| matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut));
        let owns = caps.iter().any(|c| c.mode == PassMode::Owned);
        !caps.is_empty() && (owns || !borrows)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// A borrowed argument: a closure literal passed by borrow cannot escape the call (except
    /// through `clone()`, which copies the env to the heap), so its env lives in this frame.
    pub(super) fn borrowed_arg(&mut self, a: &hir::Expr) -> Operand {
        match a.kind {
            hir::ExprKind::Closure(def) => self.closure_value(def, a.ty, true),
            _ => self.expr(a),
        }
    }

    /// The borrowed captures of closure `def` that are frozen counted values here: its body
    /// must not count them either (bit `k`: capture `k`).
    pub(super) fn frozen_captures(&mut self, def: DefId) -> u64 {
        let f = self.cx.fn_def(def);
        let mut frozen = 0u64;
        for (k, c) in f.captures.iter().enumerate() {
            let borrowed = matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut);
            if k < 64 && borrowed && self.frozen.contains(&c.outer) {
                let ty = self.info[c.outer.0 as usize].ty;
                if self.cx.holds_counted(ty) {
                    frozen |= 1 << k;
                }
            }
        }
        frozen
    }

    /// `fnCapturesNothing(f)`: `f.env == null` (module docs: only closures without
    /// captures and named functions have a null env).
    pub(super) fn fn_captures_nothing(&mut self, f: &hir::Expr) -> Operand {
        let fty = self.sub(f.ty);
        let fv = self.expr(f);
        let fp = self.place_of(fv, fty);
        let env = Operand::Copy(proj(&fp, Proj::Field(1)));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, env, cint(0, Ty::Ptr)))
    }

    /// `Intrinsic::FieldUnset` of field place `f`: its slot's first word is 0 (the field holds
    /// no value yet). The place is formed, never read as a value: an unset class pointer must
    /// not be counted. Only a value of a slot type (`unset_slot_ty`) never has 0 there once set; a
    /// field of any other type here (also a type parameter's other instances) is unset until the
    /// flag beside it is set (velt_sema `set_flags`); one without a flag never is: it reads its
    /// zero (sema `ctor_logical`).
    pub(super) fn field_unset(&mut self, f: &hir::Expr) -> Operand {
        let t = self.sub(f.ty);
        if !self.unset_slot_ty(t) {
            return match self.field_set(f) {
                Some(set) => self.rvalue_temp(Ty::Bool, Rvalue::Unary(crate::vir::UnOp::Not, set)),
                None => Operand::Const(crate::vir::Const::Bool(false), Ty::Bool),
            };
        }
        // The test itself isn't a read the slot test guards (unset_reads.rs).
        self.unset_exempt = Some(f.span);
        let p = self.place_expr(f);
        self.slot_empty(p, t)
    }

    /// The value of the flag beside the field `f` reads (`Cx::set_slot`), if it has one.
    fn field_set(&mut self, f: &hir::Expr) -> Option<Operand> {
        let hir::ExprKind::Field { base, index, .. } = &f.kind else {
            return None;
        };
        let bty = self.sub(base.ty);
        self.cx.set_slot(bty, *index)?;
        self.unset_exempt = Some(f.span);
        let p = self.place_expr(f);
        self.written_place(f, &p).map(Operand::Copy)
    }

    /// `Intrinsic::FieldLeftUnset` of field read `f`: as [`Self::field_unset`] where the field is
    /// one a constructor may leave unset (`unset_tested`), else `false` with nothing emitted.
    pub(super) fn field_left_unset(&mut self, f: &hir::Expr) -> Operand {
        let no = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        // The read, also where it is shared (an owned value's read, sema `?? d`).
        let f = super::unset_reads::unshared(f);
        let hir::ExprKind::Field { base, index, .. } = &f.kind else {
            return no;
        };
        let bty = self.sub(base.ty);
        if !self.unset_tested(bty, *index) {
            return no;
        }
        self.field_unset(f)
    }

    /// `Intrinsic::ClosureSibling(def)` in a member of a recursive closure group: `{ code of
    /// def, this closure's env }`, a new reference to the env. The members' envs have one
    /// layout (sema captures the group's variables in one order in each), and a member's env
    /// is always a counted heap env (frame_envs.rs leaves members out).
    pub(super) fn closure_sibling(&mut self, def: DefId, ty: TyId) -> Operand {
        // A group capturing nothing (functions calling each other or themselves, made closure
        // constants for their identity): the members' code takes no env, so a member is the
        // value of a closure without captures, the env-ignoring thunk its code. Its code with
        // an env would be called with a parameter it doesn't take, which WebAssembly traps on
        // (an indirect call of another function type).
        if self.cx.fn_def(def).captures.is_empty() {
            return self.closure(def, ty);
        }
        self.note_closure_env(def, ty);
        let targs = self.targs.clone();
        let code = self.cx.func(Work::Fn(def, targs.clone()));
        let ca = self.cx.closure_agg();
        let Some(env) = self.self_env else {
            // An async member holds its captures, not its env: a new env from them (each
            // call of an async closure has its own captures anyway, the assigned ones in
            // cells).
            let ea = self.cx.env_agg(def, &targs);
            let p = self.counted_alloc(Ty::Agg(ea));
            let d = cfunc(self.cx.func(Work::EnvDrop(def, targs.clone())));
            let c = cfunc(self.cx.func(Work::EnvClone(def, targs)));
            self.fill_env_from(def, p.clone(), (d, c), true, true);
            let t = self.temp(Ty::Agg(ca));
            self.assign(Place::local(t), Rvalue::Aggregate(ca, vec![cfunc(code), p]));
            let ty = self.sub(ty);
            self.own_temp(t, ty);
            return Operand::Copy(Place::local(t));
        };
        let t = self.temp(Ty::Agg(ca));
        self.assign(
            Place::local(t),
            Rvalue::Aggregate(ca, vec![cfunc(code), Operand::Copy(Place::local(env))]),
        );
        let ty = self.sub(ty);
        let v = self.share_value(Operand::Copy(Place::local(t)), ty);
        self.own_value(v, ty)
    }

    /// `ExprKind::Closure(def)`: build `{ code, env }` (instantiated with the current type args).
    pub(super) fn closure(&mut self, def: DefId, ty: TyId) -> Operand {
        self.closure_value(def, ty, false)
    }

    /// `{ code, env }` of closure `def`; `borrowed`: only borrowed by a call (see
    /// [`borrowed_arg`](Self::borrowed_arg)), so value captures may stay in a frame env too.
    fn closure_value(&mut self, def: DefId, ty: TyId, borrowed: bool) -> Operand {
        // A closure with a rest parameter: at an instance where it is a tuple, the closure's
        // code takes the tuple's elements, as its normalized function type does (`abi.rs`).
        if matches!(self.cx.raw_kind(ty), TyKind::FnPtr { rest: true, .. }) {
            super::record::named("rest_closure", || def.say());
            self.cx.rest_closures.insert(def);
        }
        self.note_closure_made(def);
        self.note_wrapper_made(def);
        self.note_closure_env(def, ty);
        // The callee may keep it, more than once (`hs.push(h); return () => h;`): what it keeps is
        // one function (closure/kept_copy.rs).
        let kept = borrowed && self.cx.hir.kept_closures().contains(&def);
        let f = self.cx.fn_def(def);
        let set = self.closure_sets(def);
        self.closure_written.extend(set);
        let targs = self.targs.clone();
        let ca = self.cx.closure_agg();
        let in_frame = self.frame_closures.contains(&def);
        // The read mode its code runs in: the literal a `with` / `write` (outside read mode) or
        // `read` (in it) is about to call runs only there; one only called here runs in this
        // function's mode; one a call borrows runs during the call, but the callee may call it
        // in a `read` callback, so plain code's asks (in a program with a lock set); any other
        // closure may run anywhere.
        let callback = std::mem::take(&mut self.lock_callback);
        let read_callback = matches!(callback, Some((d, LkMode::Read)) if d == def);
        let parent = self.cx.cur_def;
        super::record::named("closure_parent", || (def, parent, read_callback).say());
        self.cx.closure_parents.insert(def, (parent, read_callback));
        // A `read` callback plain code calls captures that code's variables only; one nested
        // in such a callback also those of the callbacks around it (leave_levels.rs). A
        // function instance counting by the counts outside read mode (`Work::Deferred`) is
        // such code for its callbacks too, at a depth of reads not known here (`own_deep`).
        // A closure only ever called while such a callback runs, nested in others or not: called
        // here (frame_envs.rs `Found::called_here`: directly, or by another closure only called
        // here), or borrowed by a call, which runs it during the call (in a `read` of its own
        // too) and keeps none of it. It runs as part of that callback, so its code is a
        // `Work::ReadOwn` too, which knows the caller's containers among what it captured
        // through the callback and those around it (leave_levels.rs `caller_capture`).
        // Beyond a frame closure of the callback itself, only one that takes an element out of
        // a container it captured and drops it there, which the `Checked` code would leave
        // counted, or keeps a closure in one (takes_out.rs): any other keeps that code, which
        // runs it right without read mode's deferred frees.
        let frame_own = in_frame && !borrowed && !self.own_nested();
        let reached = self.called_here.contains(&def) || borrowed;
        let inner = !read_callback
            && (frame_own || reached && self.runs_own(def))
            && self.mode == LkMode::Read
            && self.own_captures
            && !self.own_deep;
        let deep = read_callback && self.mode == LkMode::Deferred && !self.own_captures;
        let own = read_callback && (self.mode == LkMode::Plain || self.own_captures || deep);
        let mode = match callback {
            Some((d, m)) if d == def => m,
            _ if in_frame && !borrowed => self.mode,
            _ if borrowed || in_frame => match self.mode {
                LkMode::Plain if self.cx.has_lock_set() => LkMode::Checked,
                m => m,
            },
            _ => LkMode::Checked,
        };
        // A closure such a callback makes that may outlive it (not `inner`): it may be called
        // in read mode, as part of this callback or a later one, or outside every read.
        let escapes_own = !read_callback
            && !inner
            && mode == LkMode::Checked
            && self.mode == LkMode::Read
            && self.own_captures
            && !self.own_deep
            && !f.is_async
            && !f.is_generator
            && self.cx.has_lock_set()
            // What the `Checked` code runs right it keeps, without asking the mode each call.
            && self.runs_own(def);
        // A generic closure (glue/generic_slots.rs) is only called through its interface
        // value's table, which instantiates its code: the value has none of its own.
        let generic = f.generics as usize > targs.len();
        if f.captures.is_empty() {
            let code = match generic {
                true => cint(0, Ty::Ptr),
                false => {
                    let thunk = Work::Thunk(ThunkKind::Env(None), def, targs);
                    cfunc(self.cx.func_direct(thunk, mode))
                }
            };
            // A marked one's environment holds its header: a rest entry (closure/fn_wrappers.rs).
            if self.cx.fn_identity() || self.cx.marked_wrapper(def).is_some() {
                return self.identity_closure(def, ty, code, borrowed || in_frame, kept);
            }
            return self.rvalue_temp(
                Ty::Agg(ca),
                Rvalue::Aggregate(ca, vec![code, cint(0, Ty::Ptr)]),
            );
        }
        let frozen = self.frozen_captures(def);
        let code = match frozen {
            _ if generic => cint(0, Ty::Ptr),
            0 if own || inner => cfunc(self.cx.func_read_own(Work::Fn(def, targs.clone()), deep)),
            // Code whose mode is asked: the thread's mode picks the callback's instance.
            0 if read_callback && self.mode == LkMode::Checked => self.read_callback_code(def),
            // One that may run after the callback that made it (stored, `fs.push(take)`):
            // each call asks the thread's mode, and in read mode runs as a `ReadOwn`, which knows
            // what it captured from the callback is the caller's (`Work::ByMode`).
            0 if escapes_own => cfunc(
                self.cx
                    .func(Work::ByMode(Box::new(Work::Fn(def, targs.clone())))),
            ),
            0 => cfunc(self.cx.func_direct(Work::Fn(def, targs.clone()), mode)),
            mask => cfunc(
                self.cx
                    .func(Work::Frozen(def, targs.clone(), mask, None, vec![])),
            ),
        };
        let ea = self.cx.env_agg(def, &targs);
        // A closure holding shared cells owns references too: a frame env of one would have a
        // drop entry, and sharing an env with a drop entry retains it as a heap env, so a kept
        // copy would point into this frame.
        let owns = f.captures.iter().any(|c| c.mode == PassMode::Owned)
            || !self.cell_captures(def).is_empty()
            || !self.weak_env_captures(def).is_empty();
        let heap = !in_frame && (owns || !borrowed) && self.cx.closure_env_is_heap(def);
        let (env, drop_fn, clone_fn) = if heap {
            let p = self.counted_alloc(Ty::Agg(ea));
            let d = cfunc(self.cx.func(Work::EnvDrop(def, targs.clone())));
            let c = cfunc(self.cx.func(Work::EnvClone(def, targs)));
            (p, d, c)
        } else {
            let s = self.temp(Ty::Agg(ea));
            let p = self.addr(Place::local(s));
            // A frame env of value captures still clones to a proper heap env; one only ever
            // called is never copied.
            let c = match !in_frame && self.cx.closure_env_is_heap(def) {
                true => cfunc(self.cx.func(Work::EnvClone(def, targs.clone()))),
                false => cint(0, Ty::Ptr),
            };
            // One that owns captures drops them with the closure value, and stays in place.
            let owned = self
                .frame_captures(def)
                .iter()
                .any(|c| c.1 == PassMode::Owned)
                || !self.cell_captures(def).is_empty()
                || !self.weak_env_captures(def).is_empty();
            let d = match owned {
                true => cfunc(self.cx.func(Work::EnvDropFrame(def, targs))),
                false => cint(0, Ty::Ptr),
            };
            (p, d, c)
        };
        self.fill_env(def, env.clone(), (drop_fn, clone_fn), heap);
        if !heap {
            self.kept_copy_slot(&env, &code, ty, kept);
        }
        let t = self.temp(Ty::Agg(ca));
        let env = self.tag_wrapper_env(def, env);
        self.assign(Place::local(t), Rvalue::Aggregate(ca, vec![code, env]));
        let ty = self.sub(ty);
        self.own_temp(t, ty);
        Operand::Copy(Place::local(t))
    }

    /// `{ code, env }` of a closure without captures in a program that compares function
    /// values: the env holds nothing but is this evaluation's identity, as in JS, where each
    /// evaluation of an arrow is a new function. A closure only borrowed by a call gets a frame
    /// env (no allocation; `kept`: the callee may keep it, closure/kept_copy.rs); any other one a
    /// counted heap env.
    fn identity_closure(
        &mut self,
        def: DefId,
        ty: TyId,
        code: Operand,
        borrowed: bool,
        kept: bool,
    ) -> Operand {
        let targs = self.targs.clone();
        let ea = self.cx.env_agg(def, &targs);
        let clone_fn = cfunc(self.cx.func(Work::EnvClone(def, targs.clone())));
        let (env, drop_fn) = if borrowed {
            let s = self.temp(Ty::Agg(ea));
            (self.addr(Place::local(s)), cint(0, Ty::Ptr))
        } else {
            let p = self.counted_alloc(Ty::Agg(ea));
            (p, cfunc(self.cx.func(Work::EnvDrop(def, targs))))
        };
        self.fill_env(def, env.clone(), (drop_fn, clone_fn), !borrowed);
        if borrowed {
            self.kept_copy_slot(&env, &code, ty, kept);
        }
        let ca = self.cx.closure_agg();
        let t = self.temp(Ty::Agg(ca));
        let env = self.tag_wrapper_env(def, env);
        self.assign(Place::local(t), Rvalue::Aggregate(ca, vec![code, env]));
        if !borrowed {
            let ty = self.sub(ty);
            self.own_temp(t, ty);
        }
        Operand::Copy(Place::local(t))
    }

    /// Write the env header and the captures of closure `def` into the env at `env` (owned
    /// captures are moved in), its drop and clone functions `glue`. `heap`: a heap env, not one
    /// in this frame.
    pub(super) fn fill_env(
        &mut self,
        def: DefId,
        env: Operand,
        glue: (Operand, Operand),
        heap: bool,
    ) {
        self.fill_env_from(def, env, glue, heap, false);
    }

    /// [`fill_env`](Self::fill_env); `from_own`: from this function's own captures instead
    /// (capture `k` from local `k`, shared: a member of a recursive closure group making
    /// another, which captures the same variables in the same order).
    fn fill_env_from(
        &mut self,
        def: DefId,
        env: Operand,
        (drop_fn, clone_fn): (Operand, Operand),
        heap: bool,
        from_own: bool,
    ) {
        let f = self.cx.fn_def(def);
        let targs = self.targs.clone();
        let ea = self.cx.env_agg(def, &targs);
        let envp = self.operand_place(env, Ty::Ptr);
        let base = proj(&envp, Proj::Deref(Ty::Agg(ea)));
        self.assign(proj(&base, Proj::Field(0)), Rvalue::Use(drop_fn));
        self.assign(proj(&base, Proj::Field(1)), Rvalue::Use(clone_fn));
        let in_frame = self.frame_closures.contains(&def);
        let transfer = match !in_frame && self.cx.closure_env_is_heap(def) {
            true => cfunc(self.cx.func(Work::EnvTransfer(def, targs.clone()))),
            false => cint(0, Ty::Ptr),
        };
        self.assign(proj(&base, Proj::Field(2)), Rvalue::Use(transfer));
        self.fill_wrapper_header(def, &base);
        let header = self.cx.env_header(def);
        for (k, c) in f.captures.iter().enumerate() {
            let mut c = *c;
            if from_own {
                c.outer = hir::LocalId(k as u32);
                c.share = true;
            }
            let Some(outer) = self.local_target(c.outer) else {
                continue;
            };
            let slot = proj(&base, Proj::Field(header + k as u32));
            // `in_cell` alone: a cell this closure borrowed from its creator (a `new Promise`
            // executor's captures), whose local holds the cell pointer itself (`bind_captures`).
            // A closure made here that keeps it captures the cell too, not its value (#2798).
            let info = &self.info[c.outer.0 as usize];
            if (info.cell || info.in_cell)
                && c.mode != PassMode::Borrow
                && c.mode != PassMode::BorrowMut
            {
                // A shared cell: the env holds one more reference to it (cells.rs).
                let ptr = self.info[c.outer.0 as usize]
                    .vir
                    .unwrap_or_else(|| super::ice("cell"));
                let p = Operand::Copy(Place::local(ptr));
                self.retain_cell(p.clone());
                self.assign(slot, Rvalue::Use(p));
                continue;
            }
            // A `weak` variable by value: the slot, with a reference of the env's own
            // (weak_captures.rs); the variable keeps its own.
            let weak = self.info[c.outer.0 as usize].weak;
            if let (Some(read), PassMode::Copy | PassMode::Owned) = (weak, c.mode) {
                self.capture_weak(outer, slot, read);
                continue;
            }
            if c.counted {
                let ty = self.info[c.outer.0 as usize].ty;
                self.cx.note_share(ty);
            }
            let v = match c.mode {
                PassMode::Borrow | PassMode::BorrowMut => self.addr(outer),
                // A frozen value is not counted or taken over: the env gets a copy (frozen.rs).
                PassMode::Owned if self.frozen.contains(&c.outer) => {
                    let ty = self.info[c.outer.0 as usize].ty;
                    self.clone_value(Operand::Copy(outer), ty)
                }
                // Also a tuple out of a variable that does not own it (a borrowed parameter):
                // sema moves it as a value, but it may be counted (boxing/tuples.rs).
                PassMode::Owned if c.share || self.borrowed_tuple(c.outer) => {
                    let ty = self.info[c.outer.0 as usize].ty;
                    self.share_value(Operand::Copy(outer), ty)
                }
                PassMode::Owned => Operand::Copy(outer),
                _ => {
                    // A copy the closure keeps: a tuple in it is the captured one, which a heap
                    // env holds a share of where its type is counted (`value_captures`). The
                    // variable outlives a frame env, which refers to its tuple.
                    let ty = self.info[c.outer.0 as usize].ty;
                    let v = Operand::Copy(outer);
                    match heap {
                        true => self.capture_copy(v, ty),
                        false => {
                            self.cx.note_tuple_copy(ty);
                            v
                        }
                    }
                }
            };
            let own = f.body.locals[c.inner.0 as usize].boxed && c.mode == PassMode::Owned;
            let v = match own && self.info[c.outer.0 as usize].vir.is_some() {
                true => self.capture_cell(c.outer, v),
                false => v,
            };
            self.assign(slot, Rvalue::Use(v));
            if c.mode == PassMode::Owned && !c.share && !self.frozen.contains(&c.outer) {
                self.mark_moved(c.outer);
            }
        }
    }

    /// Closure body prologue: each captured local is a pointer into the env (value captures) or
    /// the pointer stored in it (borrowed captures).
    pub(super) fn bind_captures(
        &mut self,
        def: DefId,
        f: &FnDef,
        env: Local,
        info: &mut [Option<LInfo>],
    ) {
        let targs = self.targs.clone();
        let ea = self.cx.env_agg(def, &targs);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        let header = self.cx.env_header(def);
        for (k, c) in f.captures.iter().enumerate() {
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            let slot = proj(&base, Proj::Field(header + k as u32));
            let cell = f.body.locals[c.inner.0 as usize].boxed;
            let vir = (self.cx.ty(ty) != Ty::Unit).then(|| {
                let name = f.body.locals[c.inner.0 as usize].name.clone();
                let l = self.new_local(Ty::Ptr, Some(name));
                let ptr = match c.mode {
                    PassMode::Borrow | PassMode::BorrowMut => Rvalue::Use(Operand::Copy(slot)),
                    _ if cell => Rvalue::Use(Operand::Copy(slot)),
                    _ => Rvalue::AddrOf(slot),
                };
                self.assign(Place::local(l), ptr);
                // A call of a closure that assigns a captured cell uses it (cells.rs).
                if cell && f.body.locals[c.inner.0 as usize].mutable {
                    self.cell_check(CellCheck::Use, vec![Operand::Copy(Place::local(l))]);
                }
                l
            });
            let mut li = LInfo::new(vir, ty, true, false, LState::Init);
            // A captured cell: the env owns the reference, and a closure created here captures
            // the cell itself (`fill_env`).
            li.cell = cell && !matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut);
            li.in_cell = cell;
            // A `weak` variable's capture holds its slot word (weak_captures.rs).
            li.weak = f.body.locals[c.inner.0 as usize].weak.then_some(ty);
            info[c.inner.0 as usize] = Some(li);
        }
    }

    /// The captures closure `def` takes by move (not shared), with their env field index and
    /// concrete type: what a `with` callback took along into the lock.
    pub(super) fn moved_captures(&mut self, def: DefId) -> Vec<(u32, TyId)> {
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut out = vec![];
        for (k, c) in f.captures.iter().enumerate() {
            let cell = f.body.locals[c.inner.0 as usize].boxed;
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            if c.mode == PassMode::Owned && !c.share && !cell && self.cx.ty(ty) != Ty::Unit {
                out.push((header + k as u32, ty));
            }
        }
        out
    }

    /// The value `v` of type `ty`, captured as a copy (`PassMode::Copy`): another reference to a
    /// counted tuple in it (boxing/tuples.rs), which what keeps it owns.
    pub(super) fn capture_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        self.cx.note_tuple_copy(ty);
        match self.cx.needs_drop(ty) {
            true => self.share_value(v, ty),
            false => v,
        }
    }

    /// [`frame_captures`](Self::frame_captures) in a heap env, where a copy that holds a share
    /// (`capture_copy`) is owned.
    pub(super) fn value_captures(&mut self, def: DefId) -> Vec<(u32, PassMode, TyId)> {
        let mut out = self.frame_captures(def);
        for (_, mode, ty) in &mut out {
            if self.cx.needs_drop(*ty) {
                *mode = PassMode::Owned;
            }
        }
        out
    }

    /// Value captures of closure `def` with their env field index and concrete type (shared
    /// cells are `cell_captures`, `weak` variables `weak_env_captures`), as an env in the frame
    /// of the function that made it holds them.
    fn frame_captures(&mut self, def: DefId) -> Vec<(u32, PassMode, TyId)> {
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut out = vec![];
        for (k, c) in f.captures.iter().enumerate() {
            if f.body.locals[c.inner.0 as usize].weak {
                continue;
            }
            let cell = f.body.locals[c.inner.0 as usize].boxed;
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            if matches!(c.mode, PassMode::Copy | PassMode::Owned)
                && !cell
                && self.cx.ty(ty) != Ty::Unit
            {
                out.push((header + k as u32, c.mode, ty));
            }
        }
        out
    }

    /// `(env: ptr)`: release one reference to the (counted) env box; the last one drops the
    /// owned captures and frees it.
    pub(super) fn build_env_drop(
        cx: &'c mut super::Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let ea = lw.cx.env_agg(def, targs);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        let caps = lw.value_captures(def);
        let cells = lw.cell_captures(def);
        // A capture that holds a function value may lead back to an env like this one, as far
        // as a chain of closures goes: the drop is bracketed for the runtime (drop_depth.rs).
        let mut held: Vec<TyId> = caps
            .iter()
            .filter(|c| c.1 == PassMode::Owned)
            .map(|c| c.2)
            .collect();
        held.extend(cells.iter().map(|c| c.1));
        let bracket = held.into_iter().any(|t| lw.cx.drop_runs_unknown(t));
        let glue = bracket.then(|| cfunc(lw.cx.func(Work::EnvDrop(def, targs.to_vec()))));
        let drop = move |lw: &mut FnLower<'c, 'h>| {
            for (field, mode, ty) in caps {
                if mode == PassMode::Owned {
                    lw.drop_glue(proj(&base, Proj::Field(field)), ty);
                }
            }
            for (field, ty) in cells {
                let p = Operand::Copy(proj(&base, Proj::Field(field)));
                lw.release_cell_ptr(p, ty);
            }
            lw.drop_weak_captures(&base, def);
            lw.counted_free(Operand::Copy(Place::local(env)), Ty::Agg(ea));
        };
        let weak = lw.cx.boxing.weak_envs.get();
        lw.release_as(Operand::Copy(Place::local(env)), weak, |lw| match glue {
            Some(glue) => lw.bracket_object(Operand::Copy(Place::local(env)), glue, drop),
            None => drop(lw),
        });
        lw.terminate(Terminator::Return(super::unit()));
        let sym = format!(
            "_Genv_drop_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// `(env: ptr)`: drop the owned captures of a frame env and release its cells; the env
    /// itself lives in the frame of the function that created it (frame_envs.rs).
    pub(super) fn build_frame_env_drop(
        cx: &'c mut super::Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let ea = lw.cx.env_agg(def, targs);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        for (field, mode, ty) in lw.frame_captures(def) {
            if mode == PassMode::Owned {
                lw.drop_glue(proj(&base, Proj::Field(field)), ty);
            }
        }
        for (field, ty) in lw.cell_captures(def) {
            let p = Operand::Copy(proj(&base, Proj::Field(field)));
            lw.release_cell_ptr(p, ty);
        }
        lw.drop_weak_captures(&base, def);
        lw.terminate(Terminator::Return(super::unit()));
        let sym = format!(
            "_Genv_drop_frame_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// `(env: ptr) -> ptr`: a new env box with cloned owned captures.
    pub(super) fn build_env_clone(
        cx: &'c mut super::Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let ea = lw.cx.env_agg(def, targs);
        let src = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        // An environment reached twice in one copy is copied once, and one that holds itself
        // ends (std's transfer map): an arrow in a class field captures the object whose field
        // it is.
        let way = lw.env_way_back(def);
        let found = lw.return_env_copy(Operand::Copy(Place::local(env)), &src, way);
        let new = lw.counted_alloc(Ty::Agg(ea));
        if let Some(found) = found {
            lw.record_copy(found, Operand::Copy(Place::local(env)), new.clone());
        }
        let newp = lw.operand_place(new.clone(), Ty::Ptr);
        let dst = proj(&newp, Proj::Deref(Ty::Agg(ea)));
        lw.assign(dst.clone(), Rvalue::Use(Operand::Copy(src.clone())));
        // The source may be a frame env (null drop): the copy is a heap env.
        let drop = cfunc(lw.cx.func(Work::EnvDrop(def, targs.to_vec())));
        let clone = cfunc(lw.cx.func(Work::EnvClone(def, targs.to_vec())));
        lw.assign(proj(&dst, Proj::Field(0)), Rvalue::Use(drop));
        lw.assign(proj(&dst, Proj::Field(1)), Rvalue::Use(clone));
        let transfer = cfunc(lw.cx.func(Work::EnvTransfer(def, targs.to_vec())));
        lw.assign(proj(&dst, Proj::Field(2)), Rvalue::Use(transfer));
        lw.fill_wrapper_header(def, &dst);
        let caps = lw.value_captures(def);
        let uncopyable = caps
            .iter()
            .find(|(_, mode, ty)| *mode == PassMode::Owned && lw.cx.uncopyable(*ty));
        if let Some(&(_, _, ty)) = uncopyable {
            lw.panic_cannot_copy("a function value that captured a", ty);
        }
        for (field, mode, ty) in caps {
            if mode == PassMode::Owned {
                lw.clone_into(
                    proj(&src, Proj::Field(field)),
                    proj(&dst, Proj::Field(field)),
                    ty,
                );
            }
        }
        // A copy of the closure still shares the captured variables' cells; one for another task
        // has its own, also where it is part of an object that is copied.
        for (field, ty) in lw.cell_captures(def) {
            let slot = proj(&dst, Proj::Field(field));
            lw.retain_cell(Operand::Copy(slot.clone()));
            lw.own_cell_in_transfer(slot, ty);
        }
        lw.clone_weak_captures(&dst, def);
        lw.terminate(Terminator::Return(new));
        let sym = format!(
            "_Genv_clone_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        lw.finish(sym, vec![Ty::Ptr], Ty::Ptr)
    }
}

/// Whether an environment may lead back to itself (`FnLower::env_way_back`).
pub(super) enum WayBack {
    Never,
    /// Where one of these fields, dynamic values, holds an object.
    Objects(Vec<u32>),
    Maybe,
}

impl FnLower<'_, '_> {
    /// Whether an environment of closure `def` may lead back to itself, so that a copy of it is
    /// looked up in the transfer map (else the copy goes round without end).
    ///
    /// What a closure captured was there before it, so on the way back is a place something was
    /// stored in later: a field, an element, a captured variable's cell. The environment before
    /// that place on the way round captured an object that holds it, and is the one that says
    /// yes: a function captured as it is says nothing (its own environment does), a dynamic
    /// value only where it holds an object. In a program with calls of a function in
    /// `shared(...)`, which copy its environment, every one is looked up.
    pub(super) fn env_way_back(&mut self, def: DefId) -> WayBack {
        // A function with properties is such a place too (any_fn_props.rs).
        let props = self.cx.boxing.fn_props.get();
        if self.cx.boxing.shared_fns.get() {
            return WayBack::Maybe;
        }
        for (_, t) in self.cell_captures(def) {
            if self.cx.reaches_fn(t) {
                return WayBack::Maybe;
            }
        }
        let mut dynamic = vec![];
        for (field, mode, t) in self.value_captures(def) {
            if mode != PassMode::Owned || !self.cx.reaches_fn(t) {
                continue;
            }
            let mut inner = t;
            while let TyKind::Option(x, _) = self.cx.kind(inner) {
                inner = x;
            }
            match self.cx.kind(inner) {
                TyKind::FnPtr { .. } | TyKind::Closure(_) if !props => {}
                _ if self.cx.is_dynamic(t) && !props => dynamic.push(field),
                _ => return WayBack::Maybe,
            }
        }
        match dynamic.is_empty() {
            true => WayBack::Never,
            false => WayBack::Objects(dynamic),
        }
    }

    /// Captures of closure `def` that hold a shared cell (escaping by-value captures of a
    /// `LocalDef::boxed` variable): env field index and the variable's concrete type.
    pub(super) fn cell_captures(&mut self, def: DefId) -> Vec<(u32, TyId)> {
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut out = vec![];
        for (k, c) in f.captures.iter().enumerate() {
            let l = &f.body.locals[c.inner.0 as usize];
            if l.boxed && !l.weak && matches!(c.mode, PassMode::Copy | PassMode::Owned) {
                let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
                // A `void` variable has no storage, so no cell (abi.rs).
                if self.cx.ty(ty) != Ty::Unit {
                    out.push((header + k as u32, ty));
                }
            }
        }
        out
    }
}

pub(super) fn closure_name(hir: Whole<'_>, def: DefId) -> String {
    match hir.def(def) {
        hir::Def::Fn(f) => f.name.clone(),
        _ => format!("def{}", def.0),
    }
}
