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
//! functions whose environments last, and objects that lie where they are held (no code assigns a field
//! of such a type) of these. A constant may hold such an object too: a function with fields
//! (`Object.assign(call, { route })`), a table of functions (`{ add, all }`). What a closure captured is known to its own code alone, so
//! its drop entry is asked: called with the count [`ASK`], it makes what it captured last, then itself,
//! and answers with the count [`LASTS`]. Any other drop entry (one the runtime made, one with
//! properties, a closure with a captured variable that changes) counts down or does nothing, and so
//! says no: the count is put back, and the slot keeps the lock.
//!
//! A read asks for the slot without the lock, and looks whether the function in it lasts; one that
//! doesn't takes the lock, as before.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, DefId, ExprKind as E, PassMode, TyId, TyKind};

use super::super::hook_calls::{self as hooks};
use super::fixed::unshared;
use super::lasting_deep::{deep_of, DEEP};
use super::Access;
use crate::lower::operand::proj;
use crate::lower::whole::Whole;
use crate::lower::{cfunc, cint, record, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The count of an environment asked to last. No object has as many references.
const ASK: i128 = 1 << 42;
/// The count of one that does (`IMMORTAL`, undefined_array.rs).
const LASTS: i128 = 1 << 40;

/// The ways to the functions in a value that may last: the fields from it on, each with the type of the
/// value it is a field of; [`PAYLOAD`] in place of a field: what a nullable value of that type holds.
pub(in crate::lower) type Functions = std::rc::Rc<[Vec<(TyId, u32)>]>;

/// In a way: not a field, but the value a nullable one holds when it is not null.
const PAYLOAD: u32 = u32::MAX;

/// A nullable place and its type.
type Nullable = Option<(Place, TyId)>;

/// The slots that may hold a function that lasts, each with the ways to the functions in it.
pub(in crate::lower) type MayLast = FxHashMap<u32, Functions>;

impl Cx<'_> {
    /// The functions in slot `slot`, if it may last: nothing assigns it, and it holds functions, and else
    /// only what has no count or an atomic one.
    pub(super) fn may_last(&mut self, slot: u32) -> Option<Functions> {
        self.slots_that_may_last().get(&slot).cloned()
    }

    fn slots_that_may_last(&mut self) -> &MayLast {
        if self.may_last.is_none() {
            // Under `velt dev` a save may replace the constant; a worker's isolate has a copy of its own.
            let none = self.jit || self.has_isolates() || !self.executor_loaded();
            let found = match none {
                true => MayLast::default(),
                false => {
                    let hir = self.hir;
                    let assigned = self.reassigned().clone();
                    let made = record::table(|_| slots_made(hir, &assigned));
                    (made.into_iter())
                        .filter_map(|(slot, t)| {
                            let t = self.canon(t);
                            let mut fns = vec![];
                            self.deep_met = false;
                            let lasts = self.lasting_parts(t, &mut vec![], &mut fns);
                            // It holds an object: walked as a whole (lasting_deep.rs).
                            if std::mem::take(&mut self.deep_met) {
                                fns = vec![vec![(t, DEEP)]];
                            }
                            (lasts && !fns.is_empty()).then(|| (slot, fns.into()))
                        })
                        .collect()
                }
            };
            self.may_last = Some(found);
        }
        self.may_last.get_or_insert_default()
    }

    /// Can a value of type `t` last? Then `fns` has the ways to the functions in it: the fields from
    /// `at` on, each with the type of the value it is a field of.
    fn lasting_parts(
        &mut self,
        t: TyId,
        at: &mut Vec<(TyId, u32)>,
        fns: &mut Vec<Vec<(TyId, u32)>>,
    ) -> bool {
        if self.counts_atomically(t, 0) {
            return true;
        }
        if matches!(self.raw_kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
            fns.push(at.clone());
            return true;
        }
        // A function or nothing (`make: (() => T) | null`).
        if let TyKind::Option(f, _) = *self.raw_kind(t) {
            if matches!(self.raw_kind(f), TyKind::FnPtr { .. } | TyKind::Closure(_)) {
                fns.push(at.iter().copied().chain([(t, PAYLOAD)]).collect());
                return true;
            }
        }
        // An object, or one or nothing (`outer: Line | null`): no way names what is in it.
        let object = match *self.raw_kind(t) {
            TyKind::Option(x, _) => x,
            _ => t,
        };
        if self.may_be_lasting(object) || self.union_may_last(object) {
            self.deep_met = true;
            return true;
        }
        let object = self.value_parts(t);
        // As deep as programs write tables of functions.
        let Some(parts) = object.filter(|_| at.len() < 4) else {
            return false;
        };
        (0..).zip(parts).all(|(i, part)| {
            at.push((t, i));
            let lasts = self.lasting_parts(part, at, fns);
            at.pop();
            lasts
        })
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
    /// The functions in the value at `place`, by the ways to them; with each, the nullable place that
    /// holds it and its type, when it is a function or nothing.
    fn functions_at(&mut self, place: &Place, ways: &[Vec<(TyId, u32)>]) -> Vec<(Nullable, Place)> {
        (ways.iter())
            .map(|way| {
                let mut nullable = None;
                let at = (way.iter()).fold(place.clone(), |at, &(t, i)| match i {
                    PAYLOAD => {
                        nullable = Some((at.clone(), t));
                        self.some_payload(&at, t)
                    }
                    _ => self.unguarded_field_place(&at, t, i),
                });
                (nullable, at)
            })
            .collect()
    }

    /// Goes on where `nullable` holds a function; the block to go on at after it, where it holds none
    /// too.
    fn unless_null(&mut self, nullable: Nullable) -> Option<vir::BlockId> {
        let (at, t) = nullable?;
        let some = self.option_is_some(&at, t);
        let (there, after) = (self.new_block(), self.new_block());
        self.branch(some, there, after);
        self.switch_to(there);
        Some(after)
    }

    /// The code after a function that [`Self::unless_null`] has tested.
    fn after_null(&mut self, after: Option<vir::BlockId>) {
        if let Some(after) = after {
            self.goto(after);
            self.switch_to(after);
        }
    }

    /// The place of slot `slot`, which holds `functions`: reached with the lock only if one of them doesn't
    /// last. (Made once: to find a slot's place the slots before it are counted.)
    pub(super) fn lasting_slot(&mut self, slot: u32, functions: &Functions) -> Place {
        if deep_of(functions).is_some() {
            return self.deep_slot(slot);
        }
        self.cx.module_desc();
        self.cx.note_slot(slot);
        let block = Place::local(self.temp(Ty::Ptr));
        let args = || vec![cint(slot.into(), Ty::U64)];
        let fixed = self.cx.func(Work::ModuleAccess(Access::Fixed));
        self.call(vir::Callee::Func(fixed), args(), Some(block.clone()), false);
        let at = self.slot_in(Operand::Copy(block.clone()), slot);
        let (lock, done) = (self.new_block(), self.new_block());
        for (nullable, f) in self.functions_at(&at, functions) {
            let after = self.unless_null(nullable);
            let lasts = self.lasts(&f);
            let next = self.new_block();
            self.branch(lasts, next, lock);
            self.switch_to(next);
            self.after_null(after);
        }
        self.goto(done);
        self.switch_to(lock);
        let state = self.cx.func(Work::ModuleAccess(Access::State));
        self.call(vir::Callee::Func(state), args(), Some(block), false);
        self.goto(done);
        self.switch_to(done);
        at
    }

    /// The drop entry of environment `env`.
    fn header(&mut self, env: &Operand) -> Place {
        let hdr = self.cx.closure_agg();
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        proj(&proj(&ep, Proj::Deref(Ty::Agg(hdr))), Proj::Field(0))
    }

    /// Has the function at `place` no environment, or one that nobody counts?
    fn lasts(&mut self, place: &Place) -> Operand {
        let (env, _) = self.closure_env(place);
        self.env_lasts(env)
    }

    fn env_lasts(&mut self, env: Operand) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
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

    /// Slot `slot` of the block `block`, at `at`, has been filled: its functions last from now on, if they can.
    pub(super) fn make_last(&mut self, slot: u32, at: &Place, block: Local) {
        let Some(functions) = self.cx.may_last(slot).filter(|_| !self.dead()) else {
            return;
        };
        let on = self.cx.func(Work::ModuleAccess(Access::Lasting));
        let lasting = self.temp(Ty::Bool);
        self.call(
            vir::Callee::Func(on),
            vec![],
            Some(Place::local(lasting)),
            false,
        );
        let (ended, done) = (self.new_block(), self.new_block());
        self.when(Operand::Copy(Place::local(lasting)), done);
        self.walk_starts(slot);
        if let Some(t) = deep_of(&functions) {
            self.ask_part(at, t, ended);
            self.walk_found(slot, block);
            self.goto(done);
        } else if !self.cx.objects_last() {
            for (nullable, f) in self.functions_at(at, &functions) {
                let after = self.unless_null(nullable);
                self.ask_to_last(&f);
                self.after_null(after);
            }
            self.goto(done);
        } else {
            // Each is asked by every read: one that doesn't last says nothing about the others.
            let all = Place::local(self.temp(Ty::Bool));
            self.assign(all.clone(), Rvalue::Use(Self::ctrue()));
            for (nullable, f) in self.functions_at(at, &functions) {
                let after = self.unless_null(nullable);
                let last = self.ask_to_last(&f);
                let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(all.clone()), last);
                self.assign(all.clone(), both);
                self.after_null(after);
            }
            self.branch(Operand::Copy(all), done, ended);
        }
        self.switch_to(ended);
        self.walk_ended(slot);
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
    pub(super) fn ask_to_last(&mut self, place: &Place) -> Operand {
        let (env, _) = self.closure_env(place);
        let ask = self.cx.func(Work::ModuleAccess(Access::AskToLast));
        let out = Place::local(self.temp(Ty::Bool));
        self.call(vir::Callee::Func(ask), vec![env], Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// The body of [`Access::AskToLast`] in `self`, a bare function: its name, parameters and result.
    pub(super) fn ask_to_last_body(&mut self) -> (&'static str, Vec<Ty>, Ty) {
        let env = Operand::Copy(Place::local(self.new_local(Ty::Ptr, Some("env".into()))));
        let out = Place::local(self.temp(Ty::Bool));
        let lasts = self.env_lasts(env.clone());
        self.assign(out.clone(), Rvalue::Use(lasts.clone()));
        let (ask, done) = (self.new_block(), self.new_block());
        self.branch(lasts, done, ask);
        self.switch_to(ask);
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
        self.terminate(Terminator::Return(Operand::Copy(out)));
        ("_Gfn_ask_to_last", vec![Ty::Ptr], Ty::Bool)
    }

    /// The body of [`Access::Last`] in `self`, a bare function: its name, parameters and result.
    pub(super) fn last_body(&mut self) -> (&'static str, Vec<Ty>, Ty) {
        let env = Operand::Copy(Place::local(self.new_local(Ty::Ptr, Some("env".into()))));
        let own = Operand::Copy(Place::local(self.new_local(Ty::Ptr, Some("drop".into()))));
        let end = self.new_block();
        // Another entry in its place (a function with properties): not alone any more.
        let head = self.header(&env);
        let drop = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(head)));
        let own = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, drop, own));
        self.when(own, end);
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
        let count = self.count_place(env);
        self.assign(count, Rvalue::Use(cint(LASTS, Ty::U64)));
        self.goto(end);
        self.switch_to(end);
        self.terminate(Terminator::Return(unit()));
        ("_Gfn_last", vec![Ty::Ptr, Ty::Ptr], Ty::Unit)
    }

    /// The start of the drop entry of closure `def` at `targs`, for environment `env`: asked to last,
    /// it does and returns, or leaves the count as it is, which says no (module docs).
    pub(in crate::lower) fn answer_last(&mut self, def: DefId, targs: &[TyId], env: Local) {
        if self.cx.slots_that_may_last().is_empty() {
            return;
        }
        // A variable the function changes is in its environment itself where nobody else sees it, and in a
        // cell where somebody does.
        if self.keeps_changed(def) {
            return;
        }
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut functions = vec![];
        let mut deep = vec![];
        // Most say no at their first counted value: nothing else is asked about those.
        for (field, c) in (header..).zip(&f.captures) {
            let l = &f.body.locals[c.inner.0 as usize];
            if l.boxed || l.weak || !matches!(c.mode, PassMode::Copy | PassMode::Owned) {
                return;
            }
            let ty = self.sub(l.ty);
            let mut fns = vec![];
            self.cx.deep_met = false;
            if !self.cx.lasting_parts(ty, &mut vec![], &mut fns) {
                return;
            }
            // An object: walked as a whole (lasting_deep.rs).
            if std::mem::take(&mut self.cx.deep_met) {
                deep.push((field, ty));
            } else if !fns.is_empty() {
                functions.push((field, fns));
            }
        }
        let env = Operand::Copy(Place::local(env));
        let count = self.count_place(env.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(count)));
        let asked = Rvalue::Binary(BinOp::Eq, n, cint(ASK, Ty::U64));
        let asked = self.rvalue_temp(Ty::Bool, asked);
        let (yes, no, end) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(asked, yes, no);
        self.switch_to(yes);
        if !functions.is_empty() || !deep.is_empty() {
            let ea = self.cx.env_agg(def, targs);
            let ep = self.operand_place(env.clone(), Ty::Ptr);
            let base = proj(&ep, Proj::Deref(Ty::Agg(ea)));
            for (field, fns) in functions {
                for (nullable, f) in self.functions_at(&proj(&base, Proj::Field(field)), &fns) {
                    let after = self.unless_null(nullable);
                    let last = self.ask_to_last(&f);
                    self.when(last, end);
                    self.after_null(after);
                }
            }
            for (field, t) in deep {
                self.ask_part(&proj(&base, Proj::Field(field)), t, end);
            }
        }
        let own = cfunc(self.cx.func(Work::EnvDrop(def, targs.to_vec())));
        let last = self.cx.func(Work::ModuleAccess(Access::Last));
        self.call(vir::Callee::Func(last), vec![env, own], None, false);
        self.goto(end);
        self.switch_to(end);
        self.terminate(Terminator::Return(unit()));
        self.switch_to(no);
    }
}
