//! Dynamic callees and static interface dispatch:
//! - `Callee::Indirect`: closures / function values `{ code, env }` → `code(env, args…)`;
//! - `Callee::Virtual` and `Callee::Dyn`: vtable and interface calls (dispatch.rs);
//! - `Callee::ParamMethod`: resolved at monomorphization time through `Program::impls`.
//!
//! All dynamic calls use the *borrow ABI*: aggregates by pointer, the caller keeps ownership of
//! every argument; entries that need adapting (owned params, env param) are thunks (glue/thunk.rs).

mod bound;

use rustc_hash::FxHashMap;
use std::rc::Rc;

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::boxing::ShareKind;
use super::operand::proj;
use super::spawn_args::SpawnedOn;
use super::{cfunc, cint, ice, FnLower, ThunkKind, Work};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl super::Cx<'_> {
    /// Unify a (possibly generic) pattern type with a concrete type, binding `Param(i)`.
    pub(super) fn match_ty(&self, pat: TyId, ty: TyId, binds: &mut Vec<Option<TyId>>) -> bool {
        match (self.raw_kind(pat), self.raw_kind(ty)) {
            (TyKind::Param(n), _) => {
                let n = *n as usize;
                if binds.len() <= n {
                    binds.resize(n + 1, None);
                }
                match binds[n] {
                    Some(b) => b == ty,
                    None => {
                        binds[n] = Some(ty);
                        true
                    }
                }
            }
            (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) | (TyKind::Dyn(a, xs), TyKind::Dyn(b, ys)) => {
                a == b && self.match_all(xs, ys, binds)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => self.match_all(xs, ys, binds),
            (TyKind::Array(x), TyKind::Array(y))
            | (TyKind::Option(x, _), TyKind::Option(y, _))
            | (TyKind::Shared(x), TyKind::Shared(y))
            | (TyKind::Ptr(x), TyKind::Ptr(y)) => self.match_ty(*x, *y, binds),
            (TyKind::Result(a, b), TyKind::Result(c, d))
            | (TyKind::Map(a, b), TyKind::Map(c, d)) => {
                self.match_ty(*a, *c, binds) && self.match_ty(*b, *d, binds)
            }
            // (Whether it may reject is found too, as for a function type below.)
            (TyKind::Promise(a, b), TyKind::Promise(c, d)) => {
                let written = self.hir.types().one_error.is_none()
                    || matches!(self.raw_kind(*b), TyKind::Param(_));
                self.match_ty(*a, *c, binds) && (!written || self.match_ty(*b, *d, binds))
            }
            // A function type's error type: a type parameter of an `extend` target, also where
            // it wrote none (sema's collect/ext_fn_errors.rs).
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    throws: t,
                    rest: a,
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    throws: u,
                    rest: b,
                },
            ) => {
                // With one error type for all, whether its values throw is found, not written.
                let written = self.hir.types().one_error.is_none()
                    || matches!(self.raw_kind(*t), TyKind::Param(_));
                a == b
                    && self.match_all(p, q, binds)
                    && self.match_ty(*r, *s, binds)
                    && (!written || self.match_ty(*t, *u, binds))
            }
            _ => pat == ty,
        }
    }

    pub(super) fn match_all(
        &self,
        xs: &[TyId],
        ys: &[TyId],
        binds: &mut Vec<Option<TyId>>,
    ) -> bool {
        xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| self.match_ty(*x, *y, binds))
    }

    /// The base classes of `ty`, nearest first.
    pub(super) fn bases_of(&mut self, ty: TyId) -> Vec<TyId> {
        let mut all = self.self_and_bases(ty);
        all.remove(0);
        all
    }

    /// Type args of constructor `ctor` for `new` of class type `ty`: an inherited constructor
    /// takes those of the base class that declares it (`class D extends B<string>`: `[string]`).
    pub(super) fn ctor_type_args(&mut self, ctor: DefId, ty: TyId) -> Vec<TyId> {
        let owner = match self.fn_def(ctor).self_ty.map(|t| self.kind(t)) {
            Some(TyKind::Adt(d, _)) => d,
            _ => ice("constructor without a class `this`"),
        };
        for cand in self.self_and_bases(ty) {
            if let TyKind::Adt(d, args) = self.kind(cand) {
                if d == owner {
                    return args;
                }
            }
        }
        ice("constructor of a class outside the instantiated class's ancestry")
    }

    /// `ty` followed by its base classes (an impl for a base class also serves subclasses).
    pub(super) fn self_and_bases(&mut self, ty: TyId) -> Vec<TyId> {
        let mut out = vec![ty];
        let mut cur = ty;
        while let TyKind::Adt(d, args) = self.kind(cur) {
            match self.hir.def(d) {
                hir::Def::Adt(a) if a.base.is_some() => {
                    cur = self.subst(a.base.unwrap_or_else(|| ice("base")), &args);
                    out.push(cur);
                }
                _ => break,
            }
        }
        out
    }

    /// Indexes into `Program::impls` of the impls of `iface`, in program order (indexed once,
    /// since programs may hold thousands of impls of one interface).
    pub(super) fn impls_of(&mut self, iface: DefId) -> Rc<[u32]> {
        self.note_reader(super::kept::About::Impls(iface));
        self.impls_for(iface)
    }

    /// [`Self::impls_of`] for what an implementation of a type the program hadn't before doesn't change
    /// (kept_impls.rs): the lookup of a type's own, and what a save asks again by itself.
    pub(super) fn impls_for(&mut self, iface: DefId) -> Rc<[u32]> {
        crate::lower::record::answer_as(
            "impls_of",
            iface,
            |o| self.find_impls_of(iface, o),
            |found| {
                super::record::Said::List(
                    found.iter().map(|&i| super::record::Said::Imp(i)).collect(),
                )
            },
        )
    }

    fn find_impls_of(&mut self, iface: DefId, o: Overview<'_>) -> Rc<[u32]> {
        let index = self.iface_impls.get_or_insert_with(|| {
            let mut by_iface: FxHashMap<DefId, Vec<u32>> = FxHashMap::default();
            for (i, imp) in self.hir.all_impls(o).iter().enumerate() {
                by_iface.entry(imp.iface).or_default().push(i as u32);
            }
            by_iface.into_iter().map(|(k, v)| (k, v.into())).collect()
        });
        index.get(&iface).cloned().unwrap_or_else(|| Rc::from([]))
    }

    /// Method `slot` of impl `index` for concrete `ty`: the def and its type args. A default
    /// method takes the interface args plus the implementor as its last type param.
    pub(super) fn impl_method(&mut self, index: u32, ty: TyId, slot: u32) -> (DefId, Vec<TyId>) {
        let imp = self.hir.imp(index);
        let iface = imp.iface;
        let method = imp.methods[slot as usize];
        let hir::Def::Interface(idef) = self.hir.def(iface) else {
            ice("impl of a non-interface")
        };
        let is_default = idef.methods[slot as usize].default == Some(method);
        let (implementor, targs) =
            (self.implementor(index, ty)).unwrap_or_else(|| ice("impl does not match its type"));
        if is_default {
            let iface_args = imp.iface_args.clone();
            let mut args: Vec<TyId> = iface_args.iter().map(|&a| self.subst(a, &targs)).collect();
            args.push(implementor);
            (method, args)
        } else if let Some(args) = self.inherited_targs(method, implementor) {
            (method, args)
        } else if targs.is_empty() && self.fn_def(method).generics > 0 {
            // A method of a generic class in an implementation for one instance of it (sema's
            // `synth_ifaces`): the class's arguments, as its own table has them.
            match self.fn_def(method).self_ty.map(|t| self.kind(t)) {
                Some(TyKind::Adt(..)) => (method, self.method_targs(method, implementor)),
                _ => (method, targs),
            }
        } else {
            (method, targs)
        }
    }

    /// The type arguments of `method` where a class that `cls` extends declares it: that class's, not
    /// `cls`'s own (`Map`'s two in a `class Own<V> extends Map<string, V>`).
    fn inherited_targs(&mut self, method: DefId, cls: TyId) -> Option<Vec<TyId>> {
        let of = self.fn_def(method).self_ty?;
        let TyKind::Adt(owner, _) = self.kind(of) else {
            return None;
        };
        let mut bases = self.self_and_bases(cls).into_iter().skip(1);
        bases.find_map(|b| match self.kind(b) {
            TyKind::Adt(d, args) if d == owner => Some(args),
            _ => None,
        })
    }
}

/// What a call gives beside its result.
#[derive(Clone, Copy)]
pub(super) struct Gives {
    /// The error type its code says it throws, by which it returns its result.
    pub throws: Option<TyId>,
    /// Is it known to give no error all the same (`Cx::known_throws`)?
    pub ok: bool,
}

impl From<Option<TyId>> for Gives {
    fn from(throws: Option<TyId>) -> Gives {
        Gives { throws, ok: false }
    }
}

impl FnLower<'_, '_> {
    pub(super) fn resolve_param_method(
        &mut self,
        iface: DefId,
        iargs: &[TyId],
        slot: u32,
        recv: TyId,
    ) -> (DefId, Vec<TyId>) {
        let index = self.cx.find_impl(iface, iargs, recv);
        self.cx.impl_method(index, recv, slot)
    }

    /// A named function as a value (of function type `ty`): `{ code: env-ignoring thunk,
    /// env: null }`; the thunk converts errors when `ty` allows more than `def` throws.
    pub(super) fn fn_ref(&mut self, def: DefId, targs: &[TyId], ty: TyId) -> Operand {
        let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
        let (own, wanted) = self.fn_ref_errors(def, &targs, ty);
        if own.is_some() && wanted.is_none() {
            self.cx.meets(def, &targs, None, "its function type");
        }
        let adapt = (wanted != own).then_some(wanted).flatten();
        let kind = ThunkKind::Env(adapt);
        let thunk = self.cx.func(Work::Thunk(kind, def, targs.clone()));
        self.cx.note_fn_value(def, thunk);
        if self.cx.is_closure_literal(def) {
            self.note_made_uncounted(def);
        }
        let a = self.cx.closure_agg();
        let env = match adapt {
            Some(_) => self.adapted_env(def, targs),
            None => cint(0, Ty::Ptr),
        };
        let code = super::cfunc(thunk);
        self.note_value(&code, ty, "a named function");
        self.rvalue_temp(Ty::Agg(a), Rvalue::Aggregate(a, vec![code, env]))
    }

    /// The error type function `def` throws, and the one its value of type `ty` does: where they differ
    /// the value has an environment.
    pub(super) fn fn_ref_errors(
        &mut self,
        def: DefId,
        targs: &[TyId],
        ty: TyId,
    ) -> (Option<TyId>, Option<TyId>) {
        let f = self.cx.fn_def(def);
        let own = (!f.is_async && !f.is_generator)
            .then(|| self.cx.fn_throws(def, targs))
            .flatten();
        let wanted = match self.kind(ty) {
            TyKind::FnPtr { throws, .. } => self.cx.error_ty(Some(throws)),
            _ => None,
        };
        (own, wanted)
    }

    /// Call `target(argv…)`, lowered already (`params`: their VIR types).
    pub(super) fn call_code(
        &mut self,
        target: Operand,
        argv: Vec<Operand>,
        mut params: Vec<Ty>,
        ret: TyId,
        throws: Gives,
    ) -> Operand {
        let abi = self.cx.ret_abi(ret, throws.throws);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let callee = vir::Callee::ptr(target, params, abi.ret);
        self.finish_call(callee, argv, ret, throws)
    }

    /// Call `target(first, args…)` with the borrow ABI; `modes` are the callee's param modes
    /// (`this` first) when known; `on`: the call starts a spawned task (async_fn/ask.rs).
    pub(super) fn call_ptr(
        &mut self,
        target: Operand,
        first: Operand,
        args: &[hir::Expr],
        modes: Option<&[PassMode]>,
        (ret, throws, on): (TyId, impl Into<Gives>, Option<SpawnedOn>),
    ) -> Operand {
        let receiver_mut = modes.is_some_and(|m| m.first() == Some(&PassMode::BorrowMut));
        let arg_modes = modes.map(|m| m.get(1..).unwrap_or_default());
        let mut given = on.is_some().then(Vec::new);
        // The call that a function made to call another one passes a `spawn`'s question on to.
        let asks = std::mem::take(&mut self.ask.next);
        let spread = self.spread_last;
        let caller = std::mem::take(&mut self.read_info.as_caller) && given.is_none();
        let kept = std::mem::take(&mut self.kept_drops);
        let outer = std::mem::replace(&mut self.read_info.args_for_caller, caller);
        let gives = std::mem::take(&mut self.read_info.gives_next);
        let gives = std::mem::replace(&mut self.read_info.gives, gives);
        let (argv, params) = self.borrow_args(args, arg_modes, receiver_mut, given.as_mut());
        self.read_info.args_for_caller = outer;
        self.read_info.gives = gives;
        if asks && !self.dead() {
            self.pass_to(target.clone());
        }
        let call = (target, params, ret, throws.into());
        let v = match on.zip(given) {
            Some((on, given)) => self.ask_call(call, first, argv, (args, spread), (on, given)),
            None if caller => {
                let v = self.run_as_caller(ret, |lw| lw.call_entry_at(call, first, argv));
                self.drop_made_for_caller(kept);
                return v;
            }
            None => self.call_entry_at(call, first, argv),
        };
        self.kept_drops = kept;
        v
    }

    /// The call of a dynamic callee's code: (`target`, the types of its parameters after the
    /// first, what it returns, what it throws).
    pub(super) fn call_entry_at(
        &mut self,
        (target, mut params, ret, throws): (Operand, Vec<Ty>, TyId, Gives),
        first: Operand,
        mut argv: Vec<Operand>,
    ) -> Operand {
        argv.insert(0, first);
        params.insert(0, Ty::Ptr);
        let abi = self.cx.ret_abi(ret, throws.throws);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let callee = vir::Callee::ptr(target, params, abi.ret);
        self.finish_call(callee, argv, ret, throws)
    }

    /// A call through function value `f`, whose code takes no frozen arguments as they are
    /// (frozen.rs `unfrozen_args`) unless it is a known closure's (`call_known_fn`).
    pub(super) fn call_indirect(
        &mut self,
        f: &hir::Expr,
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
        used: bool,
    ) -> Operand {
        if transfer || !self.temps_go_early(args, ty) {
            return self.unfrozen_args(|lw| lw.call_indirect_in(f, args, ty, transfer, used));
        }
        self.start_given();
        let v = self.unfrozen_args(|lw| lw.call_indirect_in(f, args, ty, false, used));
        self.end_given(&[(v.clone(), ty)], &[], false);
        v
    }

    /// Are the temporaries of the call let go of as it returns, not at the end of the statement? In a
    /// program where a closure in one could be reported as held here by a `spawn` later in the statement
    /// (closure_left.rs). Those made for `args` where the call makes a promise, whose state has shares of
    /// its own then (`await f(counter())`); all, the share of the function called too, where its result is
    /// a plain value (`c.get() + (await spawn(run(1)))`).
    fn temps_go_early(&mut self, args: &[hir::Expr], ty: TyId) -> bool {
        if !self.has_xfer() || self.cx.hir.closure_changes().is_empty() {
            return false;
        }
        let ret = self.sub(ty);
        if matches!(self.kind(ret), TyKind::Promise(..)) {
            return args.iter().any(|a| {
                let t = self.sub(a.ty);
                self.cx.reaches_fn(t)
            });
        }
        let vt = self.cx.ty(ret);
        (vt == Ty::Unit || vt.is_scalar()) && !self.cx.needs_drop(ret)
    }

    fn call_indirect_in(
        &mut self,
        f: &hir::Expr,
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
        used: bool,
    ) -> Operand {
        // `f(...args)` of an `f: (...args: A) => R` where `A` is a tuple: its elements are
        // arguments of their own (`rest_tuple_args.rs`), which only the calls below pass.
        let spread = self.rest_tuple_arg(f, args);
        if !transfer && !spread {
            if let Some(v) = self.bound_call(f, args, ty, used) {
                return v;
            }
            if let Some(v) = self.proxy_field_call(f, args, ty) {
                return v;
            }
        }
        let fty = self.sub(f.ty);
        let throws = match self.cx.kind(fty) {
            TyKind::FnPtr { throws, .. } => self.cx.error_ty(Some(throws)),
            _ => None,
        };
        let targs = self.targs.clone();
        let throws = match self.cx.known_throws(f, &targs) {
            Some((yes, true)) => self.cx.hir.types().one_error.filter(|_| yes).into(),
            Some((false, false)) => Gives { throws, ok: true },
            None => {
                self.cx.check_unknown(f);
                Gives::from(throws)
            }
            Some((true, false)) => Gives::from(throws),
        };
        // Another member of this closure's recursive closure group, only ever called: its
        // code with this closure's env (frame_envs.rs).
        if let (hir::ExprKind::Local(l, _), Some(env), false) = (&f.kind, self.self_env, transfer) {
            if let Some(&def) = self.direct_siblings.get(l) {
                let code = self.sibling_code(def);
                let env = Operand::Copy(Place::local(env));
                let ret = self.sub(ty);
                self.spread_last = spread;
                // Its code, not its value's: an async one throws nothing (`ThunkKind::Closure`).
                let targs = self.targs.clone();
                let throws = self.cx.call_sig(def, &targs).1;
                return self.call_ptr(cfunc(code), env, args, None, (ret, throws, None));
            }
        }
        if !transfer && !spread {
            if let Some(v) = self.call_known_fn(f, args, ty, throws) {
                return v;
            }
        }
        if !transfer && is_shared_read(f) {
            let fv = self.expr(f);
            let fp = self.place_of(fv, fty);
            let (code, env) = self.shared_call_env(&fp, fty);
            self.never_fn_stop(&code, fty);
            let ret = self.sub(ty);
            self.spread_last = spread;
            return self.call_ptr(code, env, args, None, (ret, throws, None));
        }
        let ret_ty = self.sub(ty);
        let waits = matches!(self.kind(ret_ty), TyKind::Promise(..));
        let fv = match transfer {
            // A spawned call: transferred with the arguments (spawn_args.rs).
            true => self.given_on((true, fty), |lw| {
                let v = lw.consume(f);
                lw.own_value(v, fty)
            }),
            // A function value read from a holder another reference reaches (a field of a
            // counted object, an element, a shared cell): the call may replace it there
            // (`this.f = …` in the function itself), which would drop its environment while it
            // runs. It runs on a share instead, dropped after the statement. So does one whose
            // holder nothing else reaches when an argument hands the holder on or replaces the
            // function (`t.cb(t)`, `t.cb(swap(t))`).
            false if self.callee_replaceable(f) || self.callee_handed(f, args, waits) => {
                let v = self.expr(f);
                self.held_fn(v, fty)
            }
            false => self.expr(f),
        };
        let on = transfer.then(|| SpawnedOn::new(fv.clone(), fty));
        let fp = self.place_of(fv, fty);
        let code = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&fp, Proj::Field(0)))),
        );
        let env = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&fp, Proj::Field(1)))),
        );
        let ret = self.sub(ty);
        self.never_fn_stop(&code, fty);
        // The callee is unknown: every non-Copy argument is a plain borrow.
        self.spread_last = spread;
        // (A function of the caller's counts by the counts of its own variables, closure.rs.)
        self.read_info.as_caller = self.fn_as_caller(f, args, ty);
        self.call_ptr(code, env, args, None, (ret, throws, on))
    }

    /// The code and environment for a call of the function in a `shared` box at `fp`. Every thread
    /// reads that one environment, so a call runs on a copy of its own, which the environment's
    /// transfer entry makes when the code won't copy for itself (glue/transfer_env.rs); an async
    /// closure does, for each call. The copy is dropped after the statement.
    fn shared_call_env(&mut self, fp: &Place, fty: TyId) -> (Operand, Operand) {
        self.cx.note_shared_fn();
        let code = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(fp, Proj::Field(0)))),
        );
        let (held, _) = self.closure_env(fp);
        let own = self.temp(Ty::Ptr);
        let null = cint(0, Ty::Ptr);
        self.assign(Place::local(own), Rvalue::Use(null));
        let done = self.new_block();
        let has = self.non_null(held.clone());
        self.when(has, done);
        let entry = self.env_transfer_entry(held.clone());
        let has = self.non_null(entry.clone());
        self.when(has, done);
        self.cycle_safepoint_copying();
        let copy = self.env_call_copy(entry, held.clone());
        self.assign(Place::local(own), Rvalue::Use(copy));
        self.goto(done);
        self.switch_to(done);
        let fvt = self.cx.ty(fty);
        let value = self.temp(fvt);
        self.assign(
            proj(&Place::local(value), Proj::Field(0)),
            Rvalue::Use(code.clone()),
        );
        self.assign(
            proj(&Place::local(value), Proj::Field(1)),
            Rvalue::Use(Operand::Copy(Place::local(own))),
        );
        self.own_value(Operand::Copy(Place::local(value)), fty);
        let env = self.temp(Ty::Ptr);
        self.assign(Place::local(env), Rvalue::Use(held));
        let done = self.new_block();
        let has = self.non_null(Operand::Copy(Place::local(own)));
        self.when(has, done);
        self.assign(
            Place::local(env),
            Rvalue::Use(Operand::Copy(Place::local(own))),
        );
        self.goto(done);
        self.switch_to(done);
        (code, Operand::Copy(Place::local(env)))
    }

    /// A share of the function value `v` (of type `fty`), held while a call runs it. The counted
    /// environment it shares (null: none) is also in a local of its own, for
    /// [`release_held_fn`](Self::release_held_fn).
    fn held_fn(&mut self, v: Operand, fty: TyId) -> Operand {
        if self.cx.share_kind(fty) != ShareKind::Closure {
            let s = self.share_value(v, fty);
            return self.own_value(s, fty);
        }
        self.cx.note_share(fty);
        self.cx.note_tuple_copy(fty);
        let vt = self.cx.ty(fty);
        let src = self.operand_place(v, vt);
        let (held, env) = (self.temp(vt), self.temp(Ty::Ptr));
        self.share_closure(&src, &Place::local(held), Some(env));
        self.held_fns.insert(held, env);
        self.own_temp(held, fty);
        Operand::Copy(Place::local(held))
    }

    /// Drop the share [`held_fn`](Self::held_fn) took, of the counted environment in `env`. The
    /// function's holder nearly always has it still, so the count goes down here, without the
    /// call of the environment's drop function that dropping any function value makes. That one
    /// runs for the last reference, and for a weakly held environment (`RC_WEAK` is the sign
    /// bit, rc.rs `release_as`). Nothing else of the function value is needed after the call.
    pub(super) fn release_held_fn(&mut self, env: vir::Local) {
        let hdr = self.cx.closure_agg();
        let env = Operand::Copy(Place::local(env));
        let done = self.new_block();
        let counted = self.non_null(env.clone());
        self.when(counted, done);
        let c = self.count_place(env.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let s = self.rvalue_temp(Ty::I64, Rvalue::Cast(n.clone(), Ty::I64));
        let shared = Rvalue::Binary(BinOp::Gt, s, cint(1, Ty::I64));
        let shared = self.rvalue_temp(Ty::Bool, shared);
        let (dec, last) = (self.new_block(), self.new_block());
        self.branch(shared, dec, last);
        self.switch_to(last);
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        let head = proj(&ep, Proj::Deref(Ty::Agg(hdr)));
        let drop_fn = Rvalue::Use(Operand::Copy(proj(&head, Proj::Field(0))));
        let drop_fn = self.rvalue_temp(Ty::Ptr, drop_fn);
        self.call_entry(drop_fn, vec![env], vec![Ty::Ptr], Ty::Unit);
        self.goto(done);
        self.switch_to(dec);
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.goto(done);
        self.switch_to(done);
    }

    /// Is the function value `e` read from a place the call may replace: one reached through a
    /// counted object (a field, an element), or rooted in a variable held in a shared cell or a
    /// module `let`'s slot? A variable of this function or a parameter, and anything inside them
    /// stored inline, is reached by no other reference, so the callee cannot replace it.
    pub(super) fn callee_replaceable(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(l, _) => self.info[l.0 as usize].in_cell,
            // A module `let`: every function reaches its slot, the callee too (when some code
            // reassigns it), and may replace what lies inside any slot.
            K::Global(d) => self.slot_reassigned(*d),
            K::Field { base, .. } | K::Index { base, .. } => {
                let bty = self.sub(base.ty);
                self.cx.counted(bty) || self.callee_replaceable(base) || self.rooted_in_slot(base)
            }
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.callee_replaceable(base),
            _ => false,
        }
    }

    /// May the arguments `args` replace the function value `f` in the field or element it is read
    /// from, or hand its holder to the function, which may (`t.cb(t)`, #5475)? For a holder no
    /// other reference reaches ([`callee_replaceable`](Self::callee_replaceable) tells). An
    /// argument that leads to the holder, or to what holds the holder, leads to the function too,
    /// so one whose type reaches no function (`h.cmp(a, b)` of two records) hands nothing on.
    /// Nor does one whose way to the function no function value of the program writes
    /// ([`kept_by_all`](Self::kept_by_all)); `waits`: the call makes a promise, during which
    /// other code runs.
    fn callee_handed(&mut self, f: &hir::Expr, args: &[hir::Expr], waits: bool) -> bool {
        if !self.in_holder(f) {
            return false;
        }
        let mut handed = false;
        for a in args {
            // The argument's own code may replace the function.
            if self.reaches_objects(a) {
                return true;
            }
            let ty = self.sub(a.ty);
            handed |= self.cx.reaches_fn(ty);
        }
        handed && (waits || !self.kept_by_all(f, args))
    }

    /// Does no code called through a function value write what holds the function value `f`, the
    /// objects `f` is read through, or one the arguments lead to a function through (sema's
    /// `Program::code_written` and `code_writes_values`: what each closure, function used as a
    /// value and hook of the program writes, itself or through what it calls, and all that is
    /// reached below)? Whatever `f` is then, it cannot replace or drop itself.
    fn kept_by_all(&mut self, f: &hir::Expr, args: &[hir::Expr]) -> bool {
        use hir::ExprKind as K;
        let mut at = f;
        let mut holders = 0;
        loop {
            at = match &at.kind {
                K::Field { base, .. } | K::Index { base, .. } => {
                    let ty = self.sub(base.ty);
                    if self.cx.code_may_write(ty, 0) {
                        return false;
                    }
                    holders += 1;
                    base
                }
                K::UnwrapSome(base, _)
                | K::UnwrapVariant { expr: base, .. }
                | K::Downcast(base) => base,
                // A name bound to a part of an object, which the name does not tell.
                K::Local(l, _) if self.ref_bindings.contains(l) => return false,
                K::Local(..) if holders > 0 => break,
                _ => return false,
            }
        }
        args.iter().all(|a| {
            let ty = self.sub(a.ty);
            !self.cx.fn_replaceable_in(ty)
        })
    }

    /// Is the function value `f` read from a field or an element, or through a name bound to one
    /// (`t.cb?.(t)`)?
    fn in_holder(&self, f: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &f.kind {
            K::Field { .. } | K::Index { .. } => true,
            K::Local(l, _) => self.ref_bindings.contains(l),
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
                self.in_holder(base)
            }
            _ => false,
        }
    }

    /// Load the vtable pointer of the class object `obj` (of static class type `cls`).
    pub(super) fn obj_vtable(&mut self, obj: Operand, cls: TyId) -> Operand {
        let oa = self.cx.obj_agg(cls);
        let op = self.operand_place(obj, Ty::Ptr);
        let hdr = proj(&proj(&op, Proj::Deref(Ty::Agg(oa))), Proj::Field(0));
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(hdr)))
    }
}

/// Is `f` a function read out of a `shared` box?
fn is_shared_read(f: &hir::Expr) -> bool {
    matches!(
        f.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::SharedRead),
            ..
        }
    )
}
