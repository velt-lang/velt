//! Creating async states outside their poll function:
//! - [`init_state`](FnLower::init_state): write the tag and the inputs into a state place
//!   (embedded awaits, spawns, `async main`, boxed constructors);
//! - `f` itself ([`Work::Fn`] of an async def) with the ordinary calling convention: builds the
//!   state from its arguments and boxes it (`schedBox`) — a promise *value*. For async
//!   closures it is the closure's `code`, called with the borrow ABI: every call's state gets
//!   its own clone of the owned captures (an async closure may be called many times — e.g. a
//!   request handler — and its promises may outlive the closure), or, for a local async
//!   closure (`FnDef::shares_captures`) and one only a `spawn` takes off its task
//!   (`FnDef::calls_share`), another reference to them; an owned argument is another
//!   reference to the caller's value (a share, as for a direct async call: the callee sees the
//!   caller's object, #196);
//! - `f$drop` ([`Work::AsyncDrop`]): set `DROP_BIT` in the tag and run the poll function.

use rustc_hash::FxHashMap;

use velt_sema::hir::{self, DefId, LocalId, PassMode, TyId};

use super::{AsyncInfo, CLOSE_BIT, DROP_BIT};
use crate::lower::operand::proj;
use crate::lower::{cint, ice, unit, Cx, FnLower};
use crate::vir::{self, BinOp, Function, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl<'c, 'h> FnLower<'c, 'h> {
    /// A fresh (unpolled) state at `dst`: tag 0 and every stored input.
    pub(in crate::lower) fn init_state(
        &mut self,
        info: &AsyncInfo,
        dst: &Place,
        vals: Vec<Option<Operand>>,
        spawned: bool,
    ) {
        self.assign(proj(dst, Proj::Field(0)), Rvalue::Use(cint(0, Ty::U32)));
        for (i, v) in vals.into_iter().enumerate() {
            if let (Some(Some(field)), Some(v)) = (info.inputs.get(i), v) {
                self.store(proj(dst, Proj::Field(*field)), v);
            }
        }
        // The async context's frame (context.rs): the current one, or the empty context for a
        // task that may run on another thread (`spawned`), where the frame's plain count could
        // not go.
        if let (Some(field), Some(ty)) = (info.ctx, self.cx.context_frame_ty()) {
            let v = self.context_capture(ty, spawned);
            self.store(proj(dst, Proj::Field(field)), v);
        }
    }

    /// The boxed constructor of async function `def<targs>` (see module docs).
    pub(in crate::lower) fn build_async_new(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let (mut lw, params, info, s, _) = Self::ctor_state(cx, def, targs, false);
        let form = lw.value_future(def, targs, &info, s, false);
        let fut = lw.box_future(form);
        lw.terminate(Terminator::Return(fut));
        let sym = lw.cx.instance_symbol(&lw.cx.fn_def(def).name, targs);
        lw.finish(sym, params, Ty::Ptr)
    }

    /// A constructor of `def<targs>`'s state machine (async function or generator) with the
    /// ordinary calling convention: its VIR params, the layout, a local holding the initial
    /// state built from the arguments, and (with `out`) the trailing out-pointer param, which
    /// the caller adds to the params.
    pub(in crate::lower) fn ctor_state(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
        out: bool,
    ) -> (Self, Vec<Ty>, AsyncInfo, Local, Option<Local>) {
        let f = cx.fn_def(def);
        let info = cx
            .async_info(def, targs)
            .unwrap_or_else(|| ice("async state layout unavailable"));
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let closure = !f.captures.is_empty();
        let mut params = vec![];
        let env = closure.then(|| {
            params.push(Ty::Ptr);
            lw.new_local(Ty::Ptr, Some("env".into()))
        });
        let caps: FxHashMap<LocalId, usize> = f
            .captures
            .iter()
            .enumerate()
            .map(|(k, c)| (c.inner, k))
            .collect();
        let mut incoming = vec![];
        let mut regs = vec![];
        let mut rest_tuple = None;
        for p in &f.params {
            if caps.contains_key(&p.local) {
                incoming.push(None);
                continue;
            }
            if let Some(ts) = lw.rest_tuple_of(def, f, p) {
                // Its elements come one parameter each (`rest_tuple_params.rs`); the tuple
                // they make stands for the one a caller would pass by pointer.
                let mut attrs = vec![];
                let r = lw.rest_tuple_params(p, &ts, "rest", &mut params, &mut attrs);
                rest_tuple = Some((incoming.len(), r));
                incoming.push(None);
                continue;
            }
            let ty = lw.sub(p.ty);
            let vt = lw.cx.ty(ty);
            if let Some(reg) = lw.cx.reg_param(def, ty, p.mode) {
                // A small struct in registers (abi.rs `reg_param`), read from a slot.
                let vs: Vec<_> = reg
                    .tys()
                    .into_iter()
                    .map(|t| {
                        params.push(t);
                        lw.new_local(t, None)
                    })
                    .collect();
                incoming.push(Some((vs[0], vt, ty, p.mode)));
                regs.push((vs, reg));
                continue;
            }
            let pt = if let Ty::Agg(_) = vt { Ty::Ptr } else { vt };
            let l = (vt != Ty::Unit).then(|| {
                params.push(pt);
                lw.new_local(pt, None)
            });
            incoming.push(l.map(|l| (l, vt, ty, p.mode)));
        }
        let out = out.then(|| lw.new_local(Ty::Ptr, Some("ret.out".into())));
        if closure && lw.cx.answers_asked(def) {
            lw.answer_spawn();
        }
        // The rest tuple, its elements shared, goes into the state by value: the state owns
        // it (`declare_async_locals`), as a sync closure's frame does (`finish_rest_tuple`).
        let rest_val = rest_tuple.map(|(k, r)| {
            let t = lw.build_rest_tuple(r);
            (k, t.map(|t| Operand::Copy(Place::local(t))))
        });
        for (vs, reg) in regs {
            let p = lw.reg_incoming(&vs, &reg);
            for inc in incoming.iter_mut().flatten() {
                if inc.0 == vs[0] {
                    inc.0 = p;
                }
            }
        }
        if lw.copies_captures(def) {
            lw.cycle_safepoint_copying();
        }
        // Called for a task: a capture and an argument that reach one object or function get one
        // copy of it, the transfer's that made this environment and the arguments (#7291).
        let given = match env {
            Some(env)
                if lw.copied_captures(def) > 0 && lw.has_xfer() && lw.captures_meet_args(def) =>
            {
                Some(lw.xfer_parked_for(Operand::Copy(Place::local(env))))
            }
            _ => None,
        };
        // What the environment holds was asked about when it was handed over, and it holds that
        // still: nothing is reported of the copies made from it.
        if let (Some(given), Some(env)) = (&given, env) {
            let env = Operand::Copy(Place::local(env));
            lw.when_given(given, |lw| {
                lw.park_transfer(env, false);
                lw.xfer_quiet(true);
            });
        }
        // Two captures that reach one object get one copy of it (#6555).
        let as_one = lw.copied_captures(def) > 1;
        if as_one {
            let fns = lw.value_captures(def).iter().any(|c| lw.cx.reaches_fn(c.2));
            lw.xfer_begin_here(fns);
        }
        let mut vals = vec![];
        for (k, (p, inc)) in f.params.iter().zip(incoming).enumerate() {
            if let Some((rk, v)) = &rest_val {
                if *rk == k {
                    vals.push(v.clone());
                    continue;
                }
            }
            vals.push(match (caps.get(&p.local), inc, env) {
                (Some(&k), _, Some(env)) => lw.take_capture(def, env, k),
                (None, Some((l, vt, ty, mode)), _) => {
                    Some(lw.incoming_input(l, vt, ty, mode, closure))
                }
                _ => None,
            });
        }
        if as_one {
            lw.xfer_end();
        }
        if let (Some(given), Some(env)) = (&given, env) {
            let env = Operand::Copy(Place::local(env));
            lw.when_given(given, |lw| {
                lw.xfer_quiet(false);
                lw.park_transfer(env, true);
            });
        }
        let s = lw.temp(Ty::Agg(info.state));
        lw.init_state(&info, &Place::local(s), vals, false);
        (lw, params, info, s, out)
    }

    /// `f`, where the condition `given` holds.
    fn when_given(&mut self, given: &Operand, f: impl FnOnce(&mut Self)) {
        let next = self.new_block();
        self.when(given.clone(), next);
        f(self);
        self.goto(next);
        self.switch_to(next);
    }

    /// Does a call of async closure `def` copy an object it captured ([`take_capture`](Self::take_capture)'s
    /// last case)?
    fn copies_captures(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        if f.is_generator || !velt_sema::transfer_starts::copies_captures(f) {
            return false;
        }
        f.captures.iter().any(|c| {
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            matches!(c.mode, PassMode::Owned) && self.cx.needs_drop(ty)
        })
    }

    /// How many captures each call of closure `def` copies ([`take_capture`](Self::take_capture)).
    fn copied_captures(&mut self, def: DefId) -> usize {
        let f = self.cx.fn_def(def);
        if f.is_generator || f.shares_captures || f.calls_share {
            return 0;
        }
        let mut n = 0;
        for c in f.captures.iter().filter(|c| c.mode == PassMode::Owned) {
            let l = &f.body.locals[c.inner.0 as usize];
            let ty = self.sub(l.ty);
            let copied = !l.boxed && !l.weak && self.cx.unshareable_part(ty).is_none();
            n += usize::from(copied && self.cx.root_holds_counted(ty));
        }
        n
    }

    /// Capture `k` of async or generator closure `def`, taken from the environment for the
    /// state.
    fn take_capture(&mut self, def: DefId, env: Local, k: usize) -> Option<Operand> {
        let f = self.cx.fn_def(def);
        let c = f.captures[k];
        let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
        let vt = self.cx.ty(ty);
        if vt == Ty::Unit {
            return None;
        }
        let targs = self.targs.clone();
        let ea = self.cx.env_agg(def, &targs);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        let slot = proj(&base, Proj::Field(self.cx.env_header(def) + k as u32));
        if f.body.locals[c.inner.0 as usize].boxed
            && matches!(c.mode, PassMode::Copy | PassMode::Owned)
        {
            // A shared cell (a generator closure's variable that is assigned after the capture,
            // cells.rs): the state holds one more reference to it and reads through it.
            let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(slot)));
            self.retain_cell(p.clone());
            return Some(p);
        }
        if f.body.locals[c.inner.0 as usize].weak
            && matches!(c.mode, PassMode::Copy | PassMode::Owned)
        {
            // A `weak` variable: its slot, with a reference of the state's own.
            return Some(self.take_weak_capture(slot, ty));
        }
        Some(match c.mode {
            PassMode::Borrow | PassMode::BorrowMut => match vt {
                Ty::Agg(_) => Operand::Copy(slot),
                s => {
                    let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(slot)));
                    let pp = self.operand_place(p, Ty::Ptr);
                    Operand::Copy(proj(&pp, Proj::Deref(s)))
                }
            },
            PassMode::Copy => self.capture_copy(Operand::Copy(slot), ty),
            // A resource that cannot be copied is shared with the state instead (#122): the
            // call runs on the task that owns the environment, and a call spawned through a
            // function value works on a copy of the closure made for the task (callee.rs
            // `call_indirect`), whose transfer rejects a resource still referenced here.
            // So is a promise, which a copy would hand over to another task (#212).
            PassMode::Owned if self.cx.unshareable_part(ty).is_some() => {
                self.share_value(Operand::Copy(slot), ty)
            }
            // A generator sees the objects the closure captured, as in JS: its state never
            // leaves this thread (glue/transfer.rs), so the generators of one closure may share
            // them. So do the calls of a local async closure, which never leaves its task
            // (sema ownership/local_async), and of one that leaves it only by a `spawn`, which gave the
            // task an environment of its own.
            PassMode::Owned if f.is_generator || f.shares_captures || f.calls_share => {
                self.share_value(Operand::Copy(slot), ty)
            }
            PassMode::Owned => self.clone_keeping_identity(Operand::Copy(slot), ty),
        })
    }

    /// An incoming argument (param local `l`) as the value the state stores. Under the borrow
    /// ABI (async closures) the caller keeps its arguments, so owned ones are shared (a spawned
    /// call passes copies, transfer.rs).
    fn incoming_input(
        &mut self,
        l: Local,
        vt: Ty,
        ty: TyId,
        mode: PassMode,
        borrowed: bool,
    ) -> Operand {
        let value = match vt {
            Ty::Agg(_) => Operand::Copy(Place {
                local: l,
                proj: vec![Proj::Deref(vt)],
            }),
            _ => Operand::Copy(Place::local(l)),
        };
        match mode {
            PassMode::Borrow | PassMode::BorrowMut if matches!(vt, Ty::Agg(_)) => {
                Operand::Copy(Place::local(l))
            }
            PassMode::Owned if borrowed && self.cx.tracked(ty) => self.share_value(value, ty),
            PassMode::Copy => self.capture_copy(value, ty),
            _ => value,
        }
    }

    /// [`Work::AsyncDrop`]: set `DROP_BIT` in the tag and run the poll function.
    pub(in crate::lower) fn build_async_drop(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        Self::build_tag_bit(cx, def, targs, DROP_BIT, "drop")
    }

    /// [`Work::AsyncCloseStart`]: set `CLOSE_BIT` in the tag; the closer then polls.
    pub(in crate::lower) fn build_close_start(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        Self::build_tag_bit(cx, def, targs, CLOSE_BIT, "close")
    }

    /// `f$<what>(state)`: set `bit` in the tag; for `DROP_BIT` also run the poll function.
    fn build_tag_bit(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
        bit: i128,
        what: &str,
    ) -> Function {
        let info = cx
            .async_info(def, targs)
            .unwrap_or_else(|| ice("async state layout unavailable"));
        let name = cx.fn_def(def).name.clone();
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let st = lw.new_local(Ty::Ptr, Some("state".into()));
        let tag = Place {
            local: st,
            proj: vec![Proj::Deref(Ty::Agg(info.state)), Proj::Field(0)],
        };
        let t = lw.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(BinOp::BitOr, Operand::Copy(tag.clone()), cint(bit, Ty::U32)),
        );
        lw.assign(tag, Rvalue::Use(t));
        if bit == DROP_BIT {
            let d = lw.temp(Ty::U32);
            let args = vec![Operand::Copy(Place::local(st)), cint(0, Ty::Ptr)];
            lw.call(
                vir::Callee::Func(info.poll),
                args,
                Some(Place::local(d)),
                false,
            );
            lw.report_dropped(def, targs, st, d);
        }
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("{}${what}", lw.cx.instance_symbol(&name, targs));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// Initial state of a call `def<targs>(args)` in a fresh local (for spawning), unless the
    /// layout is unavailable (recursion).
    pub(in crate::lower) fn state_from_call(
        &mut self,
        def: DefId,
        targs: &[TyId],
        args: &[hir::Expr],
    ) -> Option<(AsyncInfo, Local)> {
        let info = self.cx.async_info(def, targs)?;
        let modes: Vec<PassMode> = self.cx.fn_def(def).params.iter().map(|p| p.mode).collect();
        let mut vals = self.spawned_args(args, &modes);
        // The task may run on another thread: its arguments are transferred.
        let owned: Vec<Option<TyId>> = (args.iter().zip(&modes))
            .map(|(a, m)| self.state_owns(a, *m).then_some(a.ty))
            .collect();
        // (The object of a method is no argument: nothing at the call shows that it is copied.)
        let method = self.cx.fn_def(def).self_ty.is_some();
        self.transfer_given(&mut vals, &owned, |i| method && i == 0);
        let s = self.temp(Ty::Agg(info.state));
        self.init_state(&info, &Place::local(s), vals, true);
        Some((info, s))
    }

    /// The arguments `args` of a spawned call of an async function, as
    /// [`async_args`](Self::async_args) gives them for its state, without the temporaries made
    /// for them.
    fn spawned_args(&mut self, args: &[hir::Expr], modes: &[PassMode]) -> Vec<Option<Operand>> {
        self.start_given();
        let mut vals = self.async_args(args, modes);
        let mut tied = false;
        for ((v, a), mode) in vals.iter_mut().zip(args).zip(modes) {
            let Some(v) = v else { continue };
            let borrowed = matches!(mode, PassMode::Borrow | PassMode::BorrowMut);
            if borrowed && (self.needs_drop(a.ty) || !self.vty(a.ty).is_scalar()) {
                tied = true;
            } else if !self.dead() && self.temps_owned() > 0 {
                let ty = self.sub(a.ty);
                *v = self.read_given(v, ty);
            }
        }
        let given: Vec<_> = (vals.iter().zip(args))
            .filter_map(|(v, a)| Some((v.clone()?, a.ty)))
            .collect();
        self.end_given(&given, &[], tied);
        vals
    }

    /// Initial state of a spawned async closure literal `def` taking no arguments, filled directly
    /// from the captured variables (owned captures are moved in).
    pub(in crate::lower) fn state_from_closure(
        &mut self,
        def: DefId,
    ) -> Option<(AsyncInfo, Local)> {
        let targs = self.targs.clone();
        let info = self.cx.async_info(def, &targs)?;
        let f = self.cx.fn_def(def);
        let (mut vals, mut owned) = (vec![], vec![]);
        for p in &f.params {
            let cap = f.captures.iter().find(|c| c.inner == p.local);
            let v = cap.and_then(|c| {
                if let Some(v) = self.captured_part(f, c) {
                    return Some(v);
                }
                let outer = self.local_target(c.outer)?;
                let ty = self.info[c.outer.0 as usize].ty;
                if c.counted {
                    self.cx.note_share(ty);
                }
                Some(match c.mode {
                    PassMode::Borrow | PassMode::BorrowMut => match self.cx.ty(ty) {
                        Ty::Agg(_) => self.addr(outer),
                        _ => Operand::Copy(outer),
                    },
                    // Like a closure environment (closure.rs `build_env`): a shared capture is
                    // another reference.
                    PassMode::Owned if c.share => self.share_value(Operand::Copy(outer), ty),
                    PassMode::Owned => Operand::Copy(outer),
                    PassMode::Copy => self.capture_copy(Operand::Copy(outer), ty),
                })
            });
            if let Some(c) = cap.filter(|c| c.mode == PassMode::Owned && !c.share) {
                self.mark_moved(c.outer);
            }
            vals.push(v);
            owned.push(cap.and_then(|c| {
                let ty = self.info[c.outer.0 as usize].ty;
                let owns =
                    c.mode == PassMode::Owned || c.mode == PassMode::Copy && self.needs_drop(ty);
                owns.then_some(ty)
            }));
        }
        // The task may run on another thread: its captures are transferred.
        self.transfer_given(&mut vals, &owned, |_| true);
        let s = self.temp(Ty::Agg(info.state));
        self.init_state(&info, &Place::local(s), vals, true);
        Some((info, s))
    }
}
