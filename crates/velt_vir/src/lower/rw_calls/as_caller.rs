//! A `read` callback's call of code the compiler can't see (a virtual or interface method, a
//! function value, a member of an `any`) that is given what the code outside every read holds.
//!
//! Such code is built once for every caller and asks the thread's mode (`Work::Checked`). In a
//! `read` it would count as a reader: an object of the lock set the reader did not make not at
//! all. What it changes here is the caller's, where the old value was counted and the new one has
//! to be (`this.last = item`). So the callback tells the thread, around the call, that it runs for
//! the caller (std's `lkAsCaller`): `lkCallerMode` is 2 there, and the code counts as outside a read,
//! but frees what goes last once the reads end (rc.rs `release_of`), since the reader may still
//! point at it uncounted. A call of a function known by name needs none of this: its instance for
//! the caller's counts is called (`LkMode::Deferred`).
//!
//! Code that runs so must not meet an object of the store, whose counts no reader may write. So
//! in a program with a call that is given one too, whose result can't be handed to the reader, or
//! whose receiver may be the caller's or not (whose.rs), readers take turns
//! (`Boxing::reads_mixed`, boxing/locks.rs): then nothing counts as a reader.

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, ExprKind as K, Intrinsic, LocalId, TyId, TyKind};

use super::whose::Whose;
use super::LockCall;
use crate::lower::cleanup::Awaited;
use crate::lower::record::{self, Say};
use crate::lower::{cint, takes_out, Cx, FnLower, LkMode, ScopeKind};
use crate::vir::{Operand, Place, Ty};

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
        // Such code may give a closure one of its own, and any part of it: readers take turns where the
        // closure changes that.
        self.read_info.gives_next = match self.gives(args) {
            Some(Whose::Callers) => Some(Whose::Either),
            w => w,
        };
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
            let changes = |lw: &mut Self| {
                let recv = lw.sub(args[0].ty);
                slot.is_none_or(|s| lw.slot_changes(recv, s, i))
            };
            if self.callers_value(a) {
                callers |= changes(self);
            } else if changes(self) && self.changed_mixes(a) {
                self.cx.facts.reads_mixed.set();
                return false;
            } else if self.lends_function(a)
                || !self.new_for_call(a) && !self.gives_none_of_value(a)
            {
                store = true;
            }
        }
        if !callers {
            return false;
        }
        // (What a generator holds between two steps, the reader would let go of, and an `any` doesn't
        // say what it holds: `hand_to_reader` leaves that counted.)
        let handed = !self.needs_drop(ret)
            || self.hand_ok(ret) && !self.cx.is_generator_obj(ret) && !self.cx.is_dynamic(ret);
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

    /// Is `e` a value of the code outside every read, or one of several that all are: a place in a
    /// variable the callback captured from it, what a function or a method reads from one
    /// (`m.get(k)`), or a variable given only such values?
    pub(in crate::lower) fn callers_value(&mut self, e: &hir::Expr) -> bool {
        self.own_captures && self.whose(e) == Whose::Callers
    }

    /// Is the place `e` in what the code outside every read holds: of a variable the callback
    /// captured (`captured_root`), or a field or an element of an object outside the lock set
    /// read from one (`m.get(k)!.n`)? (One of the lock set tells at run time who made it.)
    pub(in crate::lower) fn callers_place(&mut self, e: &hir::Expr) -> bool {
        if self.captured_root(e) {
            return true;
        }
        if !self.own_captures {
            return false;
        }
        let (K::Field { base, .. } | K::Index { base, .. }) = &e.kind else {
            return false;
        };
        let t = self.sub(base.ty);
        if !self.outside_lock(t) {
            if self.stops_at(base) {
                self.cx.facts.reads_mixed.set();
            }
            return false;
        }
        if self.unknown_outside(base) {
            self.cx.facts.reads_mixed.set();
        }
        self.callers_value(base)
    }

    /// Is `a` an object outside the lock set that the code outside every read holds, read from
    /// its container (`m.get(k)!.set(v)`)?
    pub(in crate::lower) fn callers_outside(&mut self, a: &hir::Expr) -> bool {
        let t = self.sub(a.ty);
        self.own_captures && self.outside_lock(t) && self.callers_value(a)
    }

    /// Is `ty` an object (or an option of one) outside the lock set that may hold one of it?
    fn outside_lock(&mut self, ty: TyId) -> bool {
        let ty = self.cx.ph_rep(ty);
        let t = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        self.cx.ty(ty) == Ty::Ptr
            && self.cx.reaches_lock_set(t)
            && !self.cx.lock_counted(t)
            && matches!(self.cx.kind(t), TyKind::Adt(..))
    }

    /// The parameters of `f` that are objects outside the lock set, or may be (an interface's).
    pub(in crate::lower) fn outside_params(&mut self, f: &hir::FnDef) -> Vec<LocalId> {
        let own = f.params.iter().skip(f.captures.len());
        let params: Vec<_> = own.map(|p| (p.local, p.ty)).collect();
        (params.into_iter())
            .filter(|&(_, t)| {
                let t = self.sub(t);
                self.outside_lock(t) || self.untold(t) && matches!(self.cx.kind(t), TyKind::Dyn(..))
            })
            .map(|(l, _)| l)
            .collect()
    }

    /// Does closure `def` change one of its parameters that is of the lock set?
    fn changes_told_params(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        let own = f.params.iter().skip(f.captures.len());
        let params: Vec<_> = own.map(|p| (p.local, p.ty)).collect();
        let told = params.into_iter().filter(|&(_, t)| {
            let t = self.sub(t);
            self.lock_ref(t).is_some()
        });
        let told = told.map(|(l, _)| (l, l)).collect();
        !self.variables_changed_in(f, told).is_empty()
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

    /// Is closure `def` given to a call (`gives`) that hands it what it changes?
    /// `reads`: it is a `read` callback.
    pub(in crate::lower) fn given_callers(&mut self, def: DefId, reads: bool) -> bool {
        if reads {
            if self.captures_proxy(def) {
                self.cx.facts.reads_mixed.set();
            }
            return false;
        }
        let gives = self.read_info.gives;
        let changed = gives.is_some() && self.changes_params(def);
        let stops = gives.is_some_and(|w| w != Whose::Unknown) && self.changes_told_params(def);
        if stops || changed && gives != Some(Whose::Callers) || self.closure_mixes(def) {
            self.cx.facts.reads_mixed.set();
        }
        let given = changed && gives == Some(Whose::Callers);
        if given {
            self.cx.as_caller.given.insert(def);
        }
        given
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
        // A way out of the call that leaves the callback too.
        let here = p.clone();
        let go: Awaited = Rc::new(move |lw: &mut FnLower| {
            let mode = std::mem::replace(&mut lw.mode, LkMode::Deferred);
            lw.drop_glue(here.clone(), ty);
            lw.mode = mode;
        });
        self.own_run(p.local, go.clone(), go);
        match vt {
            Ty::Agg(_) => self.addr(p),
            _ => Operand::Copy(p),
        }
    }

    /// The argument `a` of a call that runs for the caller, where it is made here (`made_for_caller`), else
    /// as it is passed anywhere (`passed_on`).
    pub(in crate::lower) fn made_arg(&mut self, a: &hir::Expr) -> Option<Operand> {
        if !self.new_for_call(a) {
            return self.passed_on(a);
        }
        self.read_info.args_for_caller = false;
        let v = self.made_for_caller(a);
        self.read_info.args_for_caller = true;
        Some(v)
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

    /// Does a call of the function value `f` with `args`, returning `ret`, run for the caller? One
    /// that may make a generator of the caller's variables does not: what its code holds between
    /// two steps would be let go by the reader, so readers take turns.
    pub(in crate::lower) fn fn_as_caller(
        &mut self,
        f: &hir::Expr,
        args: &[hir::Expr],
        ret: TyId,
    ) -> bool {
        if self.mode != LkMode::Read {
            return false;
        }
        let made = self.sub(ret);
        if self.cx.is_generator_obj(made) && self.whose(f) != Whose::Readers {
            self.cx.facts.reads_mixed.set();
            return false;
        }
        self.wanted_as_caller(args, ret, None)
    }

    /// Does a step of the generator `g`, sent `v`, run for the caller, which made it? One that yields what may
    /// be of the lock set, or is sent such, gives each side what the other counts: readers take turns. (In a
    /// method of its own that runs for the caller, `next`, all it is given is counted so.)
    pub(in crate::lower) fn steps_as_caller(
        &mut self,
        g: &hir::Expr,
        v: Option<&hir::Expr>,
    ) -> bool {
        if self.mode == LkMode::Deferred {
            return true;
        }
        let gty = self.sub(g.ty);
        let (y, _) = self.cx.gen_value_args(gty);
        let unit = self.cx.intern(TyKind::Unit);
        let caller = self.wanted_as_caller(std::slice::from_ref(g), unit, None);
        let own = !self.cx.reaches_lock_set(y) && v.is_none_or(|v| self.gives_none_of_value(v));
        if caller && !own {
            self.cx.facts.reads_mixed.set();
        }
        caller && own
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
            self.take_run(p.local);
            let mode = std::mem::replace(&mut self.mode, m);
            self.drop_glue(p, t);
            self.mode = mode;
        }
    }
}
