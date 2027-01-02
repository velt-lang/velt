//! A `read` callback's call of code the compiler can't see (a virtual or interface method, a
//! function value, a member of an `any`) that is given what the code outside every read holds.
//!
//! Such code is built once for every caller and asks the thread's mode (`Work::Checked`). In a
//! `read` it would count as a reader: an object of the lock set the reader did not make not at
//! all. What it changes here is the caller's, where the old value was counted and the new one has
//! to be (`this.last = item`). So the callback tells the thread, around the call, that it runs for
//! the caller (std's `lkAsCaller`): `lkMode` is 2 there, and the code counts as outside a read,
//! but frees what goes last once the reads end (rc.rs `release_of`), since the reader may still
//! point at it uncounted. A call of a function known by name needs none of this: its instance for
//! the caller's counts is called (`LkMode::Deferred`).
//!
//! Code that runs so must not meet an object of the store, whose counts no reader may write. So
//! in a program with a call that is given one too, or whose result can't be handed to the reader,
//! readers take turns (`Boxing::reads_mixed`, boxing/locks.rs): then nothing counts as a reader.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, ExprKind as K, Intrinsic, LocalId, TyId, TyKind};

use super::LockCall;
use crate::lower::cleanup::Awaited;
use crate::lower::record::{self, Say};
use crate::lower::{callers_own, cint, takes_out, Cx, FnLower, LkMode, ScopeKind};
use crate::vir::{Operand, Place, Ty};

/// How many variables of the callback `callers_value` follows to what they are bound to.
const DEPTH: u32 = 8;

/// What is known of the program's closures and methods, once asked.
#[derive(Default)]
pub(in crate::lower) struct AsCaller {
    /// The closures a `read` callback gives a call that gives them only what the code outside
    /// every read holds.
    given: FxHashSet<DefId>,
}

impl AsCaller {
    /// Forgets the closures that `edited` says an edit made again.
    pub(in crate::lower) fn forget(&mut self, edited: impl Fn(DefId) -> bool) {
        self.given.retain(|&d| !edited(d));
    }
}

impl Cx<'_> {
    /// Is closure `def` given only what the code outside every read holds (`AsCaller::given`)?
    pub(in crate::lower) fn given_callers(&self, def: DefId) -> bool {
        let given = self.as_caller.given.contains(&def);
        record::asked("given_callers", || def.say(), || given.say());
        given
    }
}

impl FnLower<'_, '_> {
    /// Does a call given `args` (the receiver first) and returning `ret`, whose code is not
    /// known here (`slot`: the receiver's method slot), run for the caller? Not one of a slot
    /// whose every method leaves the caller's as it is.
    pub(in crate::lower) fn wanted_as_caller(
        &mut self,
        args: &[hir::Expr],
        ret: TyId,
        slot: Option<u32>,
    ) -> bool {
        match self.mode {
            LkMode::Read if self.own_captures => {}
            // The code changing the caller's containers counts as the caller already; a function
            // given to it may be a reader's.
            LkMode::Deferred => {
                return args.iter().skip(1).all(|a| {
                    let t = self.sub(a.ty);
                    !self.fn_value_type(t)
                })
            }
            _ => return false,
        }
        let ret = self.sub(ret);
        let (mut callers, mut store) = (false, false);
        for (i, a) in args.iter().enumerate() {
            let t = self.sub(a.ty);
            if !self.cx.reaches_lock_set(t) && !self.cx.is_dynamic(t) {
                continue;
            }
            if self.callers_value(a) || i == 0 && self.made_by_callers(a) {
                let recv = self.sub(args[0].ty);
                callers |= slot.is_none_or(|s| self.slot_changes(recv, s, i));
            } else if !self.new_for_call(a) && !self.gives_none_of_value(a) {
                store = true;
            }
        }
        if !callers {
            return false;
        }
        let handed = !self.needs_drop(ret) || self.cx.is_dynamic(ret) || self.hand_ok(ret);
        if store || !handed {
            self.cx.facts.reads_mixed.set();
        }
        !store && handed
    }

    /// May a method at slot `slot` of a receiver of type `recv` change its argument `i` (the
    /// receiver is 0), by the code of each class or implementation?
    pub(in crate::lower) fn slot_changes(&mut self, recv: TyId, slot: u32, i: usize) -> bool {
        let (d, dynamic) = match self.cx.kind(recv) {
            TyKind::Adt(d, _) => (d, false),
            TyKind::Dyn(d, _) => (d, true),
            _ => return true,
        };
        let hir = self.cx.hir;
        let methods: Vec<DefId> = match dynamic {
            true => {
                let hir::Def::Interface(iface) = hir.def(d) else {
                    return true;
                };
                let default = iface.methods[slot as usize].default;
                let impls = self.cx.impls_for(d);
                let own = impls.iter().map(|&k| hir.imp(k).methods[slot as usize]);
                default.into_iter().chain(own).collect()
            }
            false => {
                let classes = std::iter::once(d).chain(self.cx.subclasses(d));
                classes
                    .map(|c| self.cx.adt_def(c).vtable[slot as usize])
                    .collect()
            }
        };
        methods.into_iter().any(|m| {
            let hir::Def::Fn(f) = hir.def(m) else {
                return false;
            };
            let at = match (f.self_ty, i) {
                (Some(_), _) => i,
                // A closure's own variables count by its own code (closure.rs `by_caller`).
                (None, 0) => return false,
                (None, _) => f.captures.len() + i - 1,
            };
            self.cx.changes_arg(m, at as u32)
        })
    }

    /// Is `e` a value of the code outside every read: a place in a variable the callback
    /// captured from it, what a function or a method reads from one (`m.get(k)`), or a variable
    /// bound to such a value and never given another?
    pub(in crate::lower) fn callers_value(&mut self, e: &hir::Expr) -> bool {
        self.own_captures && self.callers_value_at(e, 0)
    }

    fn callers_value_at(&mut self, e: &hir::Expr, depth: u32) -> bool {
        let e = takes_out::strip(e);
        if self.caller_object(e) {
            return true;
        }
        match &e.kind {
            K::Local(l, _) if depth < DEPTH => {
                let l = *l;
                let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
                    return false;
                };
                if f.body.locals[l.0 as usize].boxed || !self.bound_once(l) {
                    return false;
                }
                let init = callers_own::let_init(&f.body.block, l);
                init.is_some_and(|i| self.callers_value_at(&i, depth + 1))
            }
            K::Field { base, .. }
            | K::Index { base, .. }
            | K::WrapSome(base)
            | K::ToDyn { expr: base, .. } => self.callers_value_at(base, depth + 1),
            _ => false,
        }
    }

    /// Is the place `e` in what the code outside every read holds: of a variable the callback
    /// captured (`captured_root`), or a field or an element of an object outside the lock set
    /// read from one (`m.get(k)!.n`)? (One of the lock set tells at run time who made it.)
    pub(in crate::lower) fn callers_place(&mut self, e: &hir::Expr) -> bool {
        if self.captured_root(e) {
            return true;
        }
        let (K::Field { base, .. } | K::Index { base, .. }) = &e.kind else {
            return false;
        };
        let t = self.sub(base.ty);
        self.outside_lock(t) && self.callers_value(base)
    }

    /// Is `a` an object outside the lock set that the code outside every read holds, read from
    /// its container (`m.get(k)!.set(v)`)?
    pub(in crate::lower) fn callers_outside(&mut self, a: &hir::Expr) -> bool {
        let t = self.sub(a.ty);
        self.own_captures && self.outside_lock(t) && self.callers_value(a)
    }

    /// Is `ty` an object (or an option of one) outside the lock set that may hold one of it?
    fn outside_lock(&mut self, ty: TyId) -> bool {
        let t = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        self.cx.ty(ty) == Ty::Ptr
            && self.cx.reaches_lock_set(t)
            && !self.cx.lock_counted(t)
            && matches!(self.cx.kind(t), TyKind::Adt(..))
    }

    /// The parameters of `f` that are objects outside the lock set.
    pub(in crate::lower) fn outside_params(&mut self, f: &hir::FnDef) -> Vec<LocalId> {
        let own = f.params.iter().skip(f.captures.len());
        let params: Vec<_> = own.map(|p| (p.local, p.ty)).collect();
        (params.into_iter())
            .filter(|&(_, t)| {
                let t = self.sub(t);
                self.outside_lock(t)
            })
            .map(|(l, _)| l)
            .collect()
    }

    /// Those of the closure being built, where a call that gives it only what the code outside
    /// every read holds made it (`list.forEach((x) => …)` on the caller's list).
    pub(in crate::lower) fn callers_params(&mut self, f: &hir::FnDef) -> Vec<LocalId> {
        match self.cx.cur_def.is_some_and(|d| self.cx.given_callers(d)) {
            true => self.outside_params(f),
            false => vec![],
        }
    }

    /// The mode of a closure's code where a call lends it out of the callback in `mode`: one that
    /// captures nothing and changes what the caller holds (`given_callers`) counts as the caller.
    pub(in crate::lower) fn lent_mode(&mut self, def: DefId, given: bool, mode: LkMode) -> LkMode {
        match given && self.cx.fn_def(def).captures.is_empty() {
            true => LkMode::Deferred,
            false => mode,
        }
    }

    /// Is closure `def` given to a call (`gives_callers`) that hands it what it changes?
    pub(in crate::lower) fn given_callers(&mut self, def: DefId) -> bool {
        let given = self.read_info.gives_callers && self.changes_params(def);
        if given {
            self.cx.as_caller.given.insert(def);
        }
        given
    }

    /// Are `args`, of a `read` callback's call with a closure among them, all the caller's, or able
    /// to give that closure nothing of the store?
    pub(in crate::lower) fn gives_callers(&mut self, args: &[hir::Expr]) -> bool {
        let closure = args.iter().any(|a| matches!(a.kind, K::Closure(_)));
        let reader = self.mode == LkMode::Read && self.own_captures;
        reader
            && closure
            && args.iter().all(|a| {
                matches!(a.kind, K::Closure(_))
                    || self.callers_value(a)
                    || self.gives_none_of_value(a)
            })
    }

    /// Is `e` a new object the reader makes here, which it gives the callee (`o.set(new Item())`)?
    pub(in crate::lower) fn new_for_call(&self, e: &hir::Expr) -> bool {
        matches!(
            takes_out::strip(e).kind,
            K::New { .. }
                | K::AdtLit { .. }
                | K::ArrayLit(_)
                | K::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::Transfer),
                    ..
                }
        )
    }

    /// The argument `a` (`new_for_call`) of a call that runs for the caller: counted by the counts
    /// outside read mode, and let go by them after the call (`kept_drops`).
    pub(in crate::lower) fn made_for_caller(&mut self, a: &hir::Expr) -> Operand {
        let ty = self.sub(a.ty);
        let vt = self.cx.ty(ty);
        let v = self.keep_for_caller(a);
        let p = Place::local(self.copy_to_temp(v, vt));
        self.kept_drops.push((p.clone(), ty, LkMode::Deferred));
        match vt {
            Ty::Agg(_) => self.addr(p),
            _ => Operand::Copy(p),
        }
    }

    /// `call`, whose result is a `ret`, run for the caller (module docs): the thread is told
    /// before it and, on every way out, after it; what it returns is handed to the reader.
    pub(in crate::lower) fn run_as_caller(
        &mut self,
        ret: TyId,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let v = self.step_as_caller(true, call);
        let ret = self.sub(ret);
        if !self.dead() && self.mode == LkMode::Read && self.needs_drop(ret) {
            self.hand_to_reader(&v, ret);
        }
        v
    }

    /// `call`, run for the caller where `caller` says so.
    pub(in crate::lower) fn step_as_caller(
        &mut self,
        caller: bool,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        if !caller || self.dead() {
            return call(self);
        }
        self.cx.facts.as_caller.set();
        let was = self.temp(Ty::U64);
        let here = cint(i128::from(u64::MAX), Ty::U64);
        self.rw_call(LockCall::LkAsCaller, vec![here], Some(Place::local(was)));
        let back: Awaited = Rc::new(move |lw: &mut FnLower| {
            let ignored = lw.temp(Ty::U64);
            let was = Operand::Copy(Place::local(was));
            lw.rw_call(LockCall::LkAsCaller, vec![was], Some(Place::local(ignored)));
        });
        // (Drop glue has no scope of its own.)
        let bare = self.scopes.is_empty();
        if bare {
            self.push_scope(ScopeKind::Temps);
        }
        self.own_run(was, back.clone(), back.clone());
        let v = call(self);
        self.take_run(was);
        if !self.dead() {
            back(self);
        }
        if bare {
            self.pop_scope();
        }
        v
    }

    /// Does a call of the function value `f` with `args`, returning `ret`, run for the caller? Also
    /// one of the caller's function that makes a generator, which takes what it captured along.
    pub(in crate::lower) fn fn_as_caller(
        &mut self,
        f: &hir::Expr,
        args: &[hir::Expr],
        ret: TyId,
    ) -> bool {
        if self.mode != LkMode::Read {
            return false;
        }
        self.wanted_as_caller(args, ret, None) || self.makes_callers_generator(f, args, ret)
    }

    fn makes_callers_generator(&mut self, f: &hir::Expr, args: &[hir::Expr], ret: TyId) -> bool {
        let ret = self.sub(ret);
        matches!(self.cx.kind(ret), TyKind::Adt(..))
            && self.cx.is_generator_obj(ret)
            && self.own_captures
            && self.captured_root(takes_out::strip(f))
            && args.iter().all(|a| self.gives_none_of_value(a))
    }

    /// Does a step of the generator `g` run for the caller, which made it? Not one that yields
    /// what may be of the lock set: the reader takes what it gives.
    pub(in crate::lower) fn steps_as_caller(&mut self, g: &hir::Expr) -> bool {
        let gty = self.sub(g.ty);
        let (y, _) = self.cx.gen_value_args(gty);
        !self.cx.reaches_lock_set(y) && self.wanted_as_caller(std::slice::from_ref(g), y, None)
    }

    /// Is `g` a generator a function of the caller's just made, or its iterator (`for (const x of
    /// made())`)? Its code changes the caller's variables.
    fn made_by_callers(&mut self, g: &hir::Expr) -> bool {
        match &takes_out::strip(g).kind {
            K::Call {
                callee: hir::Callee::Indirect(f),
                args,
            } => {
                self.captured_root(takes_out::strip(f))
                    && args.iter().all(|a| self.gives_none_of_value(a))
            }
            K::Call {
                callee: hir::Callee::Def(d, _),
                args,
            } => {
                let iterator = self.cx.fn_def(*d).name.ends_with("[Symbol.iterator]");
                iterator && args.first().is_some_and(|a| self.made_by_callers(a))
            }
            K::Local(l, _) => {
                let l = *l;
                let f = self.cx.cur_def.map(|d| self.cx.hir.def(d));
                let Some(hir::Def::Fn(f)) = f else {
                    return false;
                };
                let fixed = !f.body.locals[l.0 as usize].boxed && self.bound_once(l);
                let init = fixed.then(|| callers_own::let_init(&f.body.block, l));
                init.flatten().is_some_and(|i| self.made_by_callers(&i))
            }
            _ => false,
        }
    }

    /// `member`, a write or a call of a member of an `any`, given `args` (the `any` first) and
    /// returning `ret`, run for the caller where these are the caller's.
    pub(in crate::lower) fn any_as_caller(
        &mut self,
        args: &[&hir::Expr],
        ret: TyId,
        member: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let args: Vec<hir::Expr> = match self.mode {
            LkMode::Read if self.own_captures => args.iter().map(|&a| a.clone()).collect(),
            _ => return member(self),
        };
        // What a write is given is kept (`keep_stored`); a method's arguments are lent.
        let lent = args.len() != 2 || !self.cx.is_unit(ret);
        if lent && args.iter().any(|a| self.new_for_call(a))
            || !self.wanted_as_caller(&args, ret, None)
        {
            return member(self);
        }
        let outer = std::mem::replace(&mut self.read_info.any_for_caller, true);
        let v = self.run_as_caller(ret, member);
        self.read_info.any_for_caller = outer;
        v
    }

    /// The value `v` a write of a member of an `any` is given, counted as the caller's in one that
    /// runs for it (`any_as_caller`).
    pub(in crate::lower) fn consume_for_member(&mut self, v: &hir::Expr) -> Operand {
        if !self.read_info.any_for_caller {
            return self.consume(v);
        }
        if self.new_for_call(v) {
            return self.keep_stored(v);
        }
        let mode = std::mem::replace(&mut self.mode, LkMode::Deferred);
        let v = self.consume(v);
        self.mode = mode;
        v
    }

    /// Lets go of what `made_for_caller` counted for a call, kept since `before`.
    pub(in crate::lower) fn drop_made_for_caller(&mut self, before: Vec<(Place, TyId, LkMode)>) {
        for (p, t, m) in std::mem::replace(&mut self.kept_drops, before) {
            let mode = std::mem::replace(&mut self.mode, m);
            self.drop_glue(p, t);
            self.mode = mode;
        }
    }
}
