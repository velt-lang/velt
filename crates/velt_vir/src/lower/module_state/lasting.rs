//! Module constants that hold a function with captures (`const Page = component(setup)`), read without
//! the module lock.
//!
//! The lock guards two things: a slot that may change, and counts, which are not atomic. The slot of a
//! constant never changes. So when an initializer has filled it, the function is made to last: its
//! environment's header words go to null, as those of an environment nobody counts, and its count
//! becomes one that never ends. A share, a drop and a transfer of a function look at these words already
//! and leave such an environment alone, so a constant's function costs nothing at any other function.
//!
//! An environment lasts if everything it captured does: values without a count or with an atomic one,
//! and functions whose environments last. What a closure captured is known to its own code alone, so
//! its drop entry is asked: called with the count [`ASK`], it makes what it captured last, then itself,
//! and answers with the count [`LASTS`]. Any other drop entry (one the runtime made, one with
//! properties, a closure with a captured variable that changes) counts down or does nothing, and so
//! says no: the count is put back, and the slot keeps the lock.
//!
//! A read asks for the slot without the lock, and looks whether the function in it lasts; one that
//! doesn't takes the lock, as before.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, DefId, ExprKind as E, PassMode, TyId, TyKind};

use super::super::hook_calls::{self as hooks};
use super::fixed::unshared;
use super::Access;
use crate::lower::operand::proj;
use crate::lower::whole::Whole;
use crate::lower::{cfunc, cint, record, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The count of an environment asked to last. No object has as many references.
const ASK: i128 = 1 << 42;
/// The count of one that does (`IMMORTAL`, undefined_array.rs).
const LASTS: i128 = 1 << 40;

impl Cx<'_> {
    /// May slot `slot`, which nothing assigns, hold a function that lasts?
    pub(super) fn may_last(&mut self, slot: u32) -> bool {
        self.slots_that_may_last().contains(&slot)
    }

    fn slots_that_may_last(&mut self) -> &FxHashSet<u32> {
        if self.may_last.is_none() {
            // Under `velt dev` a save may replace the constant; a worker's isolate has a copy of its own.
            let none = self.jit || self.isolates || !self.executor_loaded();
            let found = match none {
                true => FxHashSet::default(),
                false => {
                    let hir = self.hir;
                    let assigned = self.reassigned().clone();
                    let made = record::table(|_| slots_made(hir, &assigned));
                    (made.into_iter())
                        .filter(|(_, t)| {
                            matches!(self.raw_kind(*t), TyKind::FnPtr { .. } | TyKind::Closure(_))
                        })
                        .map(|(slot, _)| slot)
                        .collect()
                }
            };
            self.may_last = Some(found);
        }
        self.may_last.get_or_insert_default()
    }
}

/// The slots nothing assigns, with their types, but for those that hold a function written there or a
/// declared one: they are read without their slot (fixed.rs).
fn slots_made(hir: Whole<'_>, assigned: &FxHashSet<DefId>) -> Vec<(u32, TyId)> {
    let state = hir.module_state();
    let slots = state.iter().flat_map(|m| &m.slots);
    (0..)
        .zip(slots)
        .filter_map(|(i, d)| {
            let hir::Def::Global(g) = hir.def(*d) else {
                return None;
            };
            let made = match &unshared(&g.init).kind {
                E::FnRef(..) => false,
                E::Closure(c) => !matches!(hir.def(*c), hir::Def::Fn(f) if f.captures.is_empty()),
                _ => true,
            };
            (made && !g.weak && !assigned.contains(d)).then_some((i, g.ty))
        })
        .collect()
}

impl FnLower<'_, '_> {
    fn holds_fn(&mut self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
    }

    /// The block, to read slot `slot`: with the lock only if the function in it doesn't last.
    pub(super) fn lasting_block(&mut self, slot: u32) -> Operand {
        let block = Place::local(self.temp(Ty::Ptr));
        let args = || vec![cint(slot.into(), Ty::U64)];
        let fixed = self.cx.func(Work::ModuleAccess(Access::Fixed));
        self.call(vir::Callee::Func(fixed), args(), Some(block.clone()), false);
        let at = self.slot_in(Operand::Copy(block.clone()), slot);
        let lasts = self.lasts(&at);
        let (lock, done) = (self.new_block(), self.new_block());
        self.branch(lasts, done, lock);
        self.switch_to(lock);
        let state = self.cx.func(Work::ModuleAccess(Access::State));
        self.call(vir::Callee::Func(state), args(), Some(block.clone()), false);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(block)
    }

    /// The drop entry of environment `env`.
    fn header(&mut self, env: &Operand) -> Place {
        let hdr = self.cx.closure_agg();
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        proj(&proj(&ep, Proj::Deref(Ty::Agg(hdr))), Proj::Field(0))
    }

    /// Has the function at `place` no environment, or one that nobody counts?
    fn lasts(&mut self, place: &Place) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
        let (env, _) = self.closure_env(place);
        let done = self.new_block();
        let some = self.non_null(env.clone());
        self.when(some, done);
        let head = self.header(&env);
        let drop = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(head)));
        let null = Rvalue::Binary(BinOp::Eq, drop, cint(0, Ty::Ptr));
        self.assign(out.clone(), null);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Slot `slot` of the block at `state` has been filled: its function lasts from now on, if it can.
    pub(super) fn make_last(&mut self, slot: u32, state: Local) {
        if self.dead() || !self.cx.may_last(slot) {
            return;
        }
        let on = self.cx.func(Work::ModuleAccess(Access::Lasting));
        let lasting = self.temp(Ty::Bool);
        self.call(
            vir::Callee::Func(on),
            vec![],
            Some(Place::local(lasting)),
            false,
        );
        let done = self.new_block();
        self.when(Operand::Copy(Place::local(lasting)), done);
        let at = self.slot_in(Operand::Copy(Place::local(state)), slot);
        self.ask_to_last(&at);
        self.goto(done);
        self.switch_to(done);
    }

    /// The body of [`Access::Lasting`] in `self`, a bare function: its name, parameters and result. Not
    /// where the module lock isn't used, and with the leak counters on (sched_module.velt `lasting`).
    pub(super) fn lasting_access_body(&mut self) -> (&'static str, Vec<Ty>, Ty) {
        let on = match self.cx.module_sched() {
            true => {
                let on = hooks::sched_module_lasting(self).emit(self).op();
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, on, cint(0, Ty::U8)))
            }
            false => Operand::Const(vir::Const::Bool(false), Ty::Bool),
        };
        self.terminate(Terminator::Return(on));
        ("_Gmodule_lasting", vec![], Ty::Bool)
    }

    /// Makes the function at `place` last; whether it does.
    fn ask_to_last(&mut self, place: &Place) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let lasts = self.lasts(place);
        self.assign(out.clone(), Rvalue::Use(lasts.clone()));
        let (ask, done) = (self.new_block(), self.new_block());
        self.branch(lasts, done, ask);
        self.switch_to(ask);
        let (env, _) = self.closure_env(place);
        let count = self.count_place(env.clone());
        let was = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(count.clone())));
        // A mark in it (a weak reference): not one that only counts.
        let plain = Rvalue::Binary(BinOp::Lt, was.clone(), cint(LASTS, Ty::U64));
        let plain = self.rvalue_temp(Ty::Bool, plain);
        self.when(plain, done);
        self.assign(count.clone(), Rvalue::Use(cint(ASK, Ty::U64)));
        let head = self.header(&env);
        let drop = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(head)));
        self.call_entry(drop, vec![env], vec![Ty::Ptr], Ty::Unit);
        let now = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(count.clone())));
        let yes = Rvalue::Binary(BinOp::Eq, now, cint(LASTS, Ty::U64));
        let yes = self.rvalue_temp(Ty::Bool, yes);
        self.assign(out.clone(), Rvalue::Use(yes.clone()));
        let back = self.new_block();
        self.branch(yes, done, back);
        self.switch_to(back);
        self.assign(count, Rvalue::Use(was));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The start of the drop entry of closure `def` at `targs`, for environment `env`: asked to last,
    /// it does and returns, or leaves the count as it is, which says no (module docs).
    pub(in crate::lower) fn answer_last(&mut self, def: DefId, targs: &[TyId], env: Local) {
        if self.cx.slots_that_may_last().is_empty() {
            return;
        }
        let caps = self.value_captures(def);
        if !self.cell_captures(def).is_empty() || !self.weak_env_captures(def).is_empty() {
            return;
        }
        let mut fns = vec![];
        for (field, mode, ty) in caps {
            match self.holds_fn(ty) {
                true if mode == PassMode::Owned => fns.push(field),
                _ if self.cx.counts_atomically(ty, 0) => {}
                _ => return,
            }
        }
        let env = Operand::Copy(Place::local(env));
        let count = self.count_place(env.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(count.clone())));
        let asked = Rvalue::Binary(BinOp::Eq, n, cint(ASK, Ty::U64));
        let asked = self.rvalue_temp(Ty::Bool, asked);
        let (yes, no, end) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(asked, yes, no);
        self.switch_to(yes);
        // Another entry in its place (a function with properties): not alone any more.
        let head = self.header(&env);
        let drop = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(head)));
        let own = cfunc(self.cx.func(Work::EnvDrop(def, targs.to_vec())));
        let own = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, drop, own));
        self.when(own, end);
        let ea = self.cx.env_agg(def, targs);
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(ea)));
        for field in fns {
            let last = self.ask_to_last(&proj(&base, Proj::Field(field)));
            self.when(last, end);
        }
        let (word, _) = self.cx.size_align(Ty::Ptr);
        for i in 0..3 {
            let by = cint(i128::from(word) * i, Ty::I64);
            let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, env.clone(), by));
            let at = self.operand_place(at, Ty::Ptr);
            self.assign(
                proj(&at, Proj::Deref(Ty::Ptr)),
                Rvalue::Use(cint(0, Ty::Ptr)),
            );
        }
        self.assign(count, Rvalue::Use(cint(LASTS, Ty::U64)));
        self.goto(end);
        self.switch_to(end);
        self.terminate(Terminator::Return(unit()));
        self.switch_to(no);
    }
}
