//! A closure that changes a variable it captured, handed to another task while the task that
//! made it still uses the closure or the variable. The other task gets a copy (transfer_env.rs),
//! so a change made on one side is not seen on the other, where in JavaScript both change one
//! variable. The check refuses that where it sees the closure cross (velt_sema
//! `ownership/local_async`); what a task throws or rejects with it leaves to this report: a value
//! of a dynamic type, which would else stand for everything the program throws anywhere.
//!
//! The question is asked when the transfer ends. The transfer holds the closure's environment and
//! the variables it changes ([`FnLower::watch_changed`]), and once it has released what it copied,
//! one that something else still holds is in use where it was made. Two closures over one variable
//! that cross together, their maker done, share one variable there too, and a closure nothing else
//! holds moves: neither is reported.
//!
//! All of it is in the closure's own transfer entry, which only such a closure has: nothing else
//! that crosses pays for it.

use velt_sema::hir::{DefId, PassMode, TyId};

use super::transfer::NO_TRANSFER;
use crate::lower::closure::closure_name;
use crate::lower::frozen_mark::FROZEN;
use crate::lower::operand::proj;
use crate::lower::rc_tracked::TRACKED_COUNT;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{AggId, BinOp, Function, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// What the transfer holds until it ends, of a closure's environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::lower) enum Watched {
    /// The environment itself.
    Env,
    /// The cell of the captured variable in this field.
    Cell(u32),
    /// The object in this field, which the captured variable holds.
    Object(u32),
    /// Nothing to ask: the environment, whose copy took this reference's place.
    Replaced,
}

/// The bit marking a watched object among what a transfer releases when it ends (std's
/// transfer.velt `WATCHED`): objects are aligned to 8.
const WATCHED: i128 = 1;

/// The key in the transfer map that says an async closure changing something through a closure it
/// captured is among what crosses: no object's address, nor one with [`WATCHED`].
const WATCHING: i128 = 3;

/// The key that says the transfer makes copies by design: the snapshot an install takes of module
/// state, and each worker's copy of it (std's sched_isolate.velt `COPIED`).
const COPIED: i128 = 5;

impl<'c, 'h> FnLower<'c, 'h> {
    /// The captured variables closure `def` changes itself (`Program::closure_changes`);
    /// one it changes through another closure it captured is that closure's to report.
    pub(super) fn changed_captures(
        &mut self,
        def: DefId,
        caps: &[(u32, PassMode, TyId)],
        cells: &[(u32, TyId)],
    ) -> Vec<Watched> {
        let Some((_, changes)) = self.cx.hir.closure_changes().get(&def) else {
            return vec![];
        };
        let mut out = vec![];
        for &(field, _) in cells {
            if changes.iter().any(|(n, _)| *n == self.captured(def, field)) {
                out.push(Watched::Cell(field));
            }
        }
        for &(field, mode, ty) in caps {
            if mode == PassMode::Owned
                && self.cx.counted(ty)
                && changes.iter().any(|(n, _)| *n == self.captured(def, field))
            {
                out.push(Watched::Object(field));
            }
        }
        out
    }

    /// The name of the variable in environment field `field` of closure `def`.
    fn captured(&self, def: DefId, field: u32) -> String {
        let f = self.cx.fn_def(def);
        let c = &f.captures[(field - self.cx.env_header(def)) as usize];
        f.body.locals[c.inner.0 as usize].name.clone()
    }

    /// In the transfer entry of closure `def`: the environment `env`, which something else holds
    /// too, is copied. Whether what holds it stays here is known when the transfer ends.
    pub(super) fn watch_env(&mut self, def: DefId, targs: &[TyId], env: Local, any: bool) {
        if any {
            self.when_watching(def, |lw| {
                lw.watch(def, targs, Operand::Copy(Place::local(env)), Watched::Env);
            });
        }
    }

    /// In the transfer entry: the same for the variables in `left`, of the environment `env` as
    /// the maker has it. A copy of it holds copies of the objects.
    pub(super) fn watch_changed(
        &mut self,
        def: DefId,
        targs: &[TyId],
        env: Local,
        agg: AggId,
        left: &[Watched],
    ) {
        if left.is_empty() {
            return;
        }
        // A transfer that keeps what a `read` callback's caller holds stays on this thread.
        self.unless_kept(|lw| {
            lw.when_watching(def, |lw| lw.watch_fields(def, targs, env, agg, left))
        });
    }

    fn watch_fields(
        &mut self,
        def: DefId,
        targs: &[TyId],
        env: Local,
        agg: AggId,
        left: &[Watched],
    ) {
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(agg)));
        for &w in left {
            let (Watched::Cell(field) | Watched::Object(field)) = w else {
                continue;
            };
            let slot = proj(&base, Proj::Field(field));
            let at = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(slot)));
            let next = self.new_block();
            let some = self.non_null(at.clone());
            self.when(some, next);
            let one = self.watched_alone(def, at.clone(), w);
            let shared = self.new_block();
            self.branch(one, next, shared);
            self.switch_to(shared);
            // Made in this transfer, with the environment's copy: not the maker's.
            let found = self.temp(Ty::Ptr);
            self.xfer_find(at.clone(), Place::local(found));
            let copy = Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(found)), at.clone());
            let copy = self.rvalue_temp(Ty::Bool, copy);
            let makers = self.new_block();
            self.branch(copy, next, makers);
            self.switch_to(makers);
            self.watch(def, targs, at, w);
            self.goto(next);
            self.switch_to(next);
        }
    }

    /// In the transfer entry of async closure `def`, which changes something: the closures it
    /// captured, which its transfer hands over next, may be what changes it.
    pub(super) fn watch_captured(&mut self, def: DefId, caps: &[(u32, PassMode, TyId)]) {
        if self.watches_captured(def, caps) {
            let mark = cint(WATCHING, Ty::Ptr);
            self.xfer_record(mark.clone(), mark);
        }
    }

    /// Does [`Self::watch_captured`] say something for `def`?
    pub(super) fn watches_captured(&mut self, def: DefId, caps: &[(u32, PassMode, TyId)]) -> bool {
        let changes = self.cx.hir.closure_changes().get(&def).is_some();
        changes && self.cx.fn_def(def).is_async && caps.iter().any(|c| self.cx.reaches_fn(c.2))
    }

    /// `f`, for a closure `def` that is reported wherever it crosses; for another only where an
    /// async closure that changes something through it crosses ([`Self::watch_captured`]): by
    /// itself it runs on a copy.
    fn when_watching(&mut self, def: DefId, f: impl FnOnce(&mut Self)) {
        let own = self.cx.hir.closure_changes().get(&def);
        if let Some((true, changes)) = own {
            // An arrow in a field of its object: the two hold each other, also where nothing else
            // holds either (`spawn(run(new C().d))`), which the counts don't tell. So one handed over
            // as what it is, not thrown, isn't reported for what it changes of `this` (#7219).
            if !self.has_xfer() || changes.iter().any(|(name, _)| name != "this") {
                return f(self);
            }
            let given = self.xfer_is_given();
            let (report, done) = (self.new_block(), self.new_block());
            self.branch(given, done, report);
            self.switch_to(report);
            f(self);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        let marked = self.recorded(cint(WATCHING, Ty::Ptr));
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(marked, yes, done);
        self.switch_to(yes);
        f(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// Is `p` held once?
    fn watched_alone(&mut self, def: DefId, p: Operand, w: Watched) -> Operand {
        match w {
            Watched::Object(field) => {
                let ty = self.captured_ty(def, field);
                match self.cx.lock_counted(ty) {
                    true => self.unique_of(p, ty),
                    false => {
                        let tracked = self.cx.tracked_class(ty);
                        self.counted_once(p, tracked)
                    }
                }
            }
            Watched::Env | Watched::Replaced | Watched::Cell(_) => self.counted_once(p, false),
        }
    }

    /// Is the count of `p` 1, whatever else its count word says: weak references to it, a frozen
    /// mark, its place in a tracked set?
    fn counted_once(&mut self, p: Operand, tracked: bool) -> Operand {
        let c = Operand::Copy(self.count_place(p));
        let mask = match tracked {
            true => TRACKED_COUNT,
            false => FROZEN - 1,
        };
        let k = Rvalue::Binary(BinOp::BitAnd, c, cint(mask, Ty::U64));
        let k = self.rvalue_temp(Ty::U64, k);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, k, cint(1, Ty::U64)))
    }

    fn captured_ty(&mut self, def: DefId, field: u32) -> TyId {
        let f = self.cx.fn_def(def);
        let c = &f.captures[(field - self.cx.env_header(def)) as usize];
        self.sub(f.body.locals[c.inner.0 as usize].ty)
    }

    /// Is `key` in the map of the transfer under way?
    fn recorded(&mut self, key: Operand) -> Operand {
        let found = self.temp(Ty::Ptr);
        self.xfer_find(key, Place::local(found));
        let n = self.cast_to(Operand::Copy(Place::local(found)), Ty::Ptr, Ty::U64);
        let is = Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64));
        self.rvalue_temp(Ty::Bool, is)
    }

    /// Gives up a reference to `env`, an environment of closure `def` that was copied, when the
    /// transfer ends: until then its count and its address stay what the map knows it by.
    pub(super) fn release_env_later(&mut self, def: DefId, targs: &[TyId], env: Operand) {
        let left = Work::EnvLeft(def, targs.to_vec(), Watched::Replaced);
        let left = cfunc(self.cx.func(left));
        let deferred = self.xfer_defer(env.clone(), left);
        let (now, done) = (self.new_block(), self.new_block());
        self.branch(deferred, done, now);
        self.switch_to(now);
        self.release_count(env);
        self.goto(done);
        self.switch_to(done);
    }

    /// Holds `p` until the transfer ends and asks then, once for each object.
    fn watch(&mut self, def: DefId, targs: &[TyId], p: Operand, w: Watched) {
        let key = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p.clone(), cint(WATCHED, Ty::I64)),
        );
        let (first, done, now) = (self.new_block(), self.new_block(), self.new_block());
        let ask = self.new_block();
        let copied = self.recorded(cint(COPIED, Ty::Ptr));
        self.branch(copied, done, ask);
        self.switch_to(ask);
        let seen = self.recorded(key.clone());
        self.branch(seen, done, first);
        self.switch_to(first);
        match w {
            Watched::Object(field) => {
                let ty = self.captured_ty(def, field);
                self.retain_of(p.clone(), ty);
            }
            Watched::Env | Watched::Replaced | Watched::Cell(_) => self.retain(p.clone()),
        }
        let ask = cfunc(self.cx.func(Work::EnvLeft(def, targs.to_vec(), w)));
        self.xfer_record(key.clone(), key.clone());
        let deferred = self.xfer_defer(key, ask);
        self.branch(deferred, done, now);
        // Outside a transfer nothing is released later.
        self.switch_to(now);
        self.report_left(def, w);
        self.goto(done);
        self.switch_to(done);
    }

    /// `(slot: ptr)`: the transfer that held the object in `slot` is over. Gives it back when
    /// nothing else holds it, and clears `slot`; else reports closure `def`, or leaves it be while
    /// `slot` has the mark ([`WATCHED`]): another watched object may hold it.
    pub(in crate::lower) fn build_env_left(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
        w: Watched,
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let slot = lw.new_local(Ty::Ptr, Some("slot".into()));
        let place = proj(&Place::local(slot), Proj::Deref(Ty::Ptr));
        if w == Watched::Replaced {
            // The entry its header has: one with properties has std's there (`release_count`).
            let hdr = lw.cx.closure_agg();
            let env = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place)));
            let ep = lw.operand_place(env.clone(), Ty::Ptr);
            let drop = proj(&proj(&ep, Proj::Deref(Ty::Agg(hdr))), Proj::Field(0));
            let drop = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(drop)));
            lw.call_entry(drop, vec![env], vec![Ty::Ptr], Ty::Unit);
            return lw.finish_env_left(def, targs, "replaced".into());
        }
        let word = lw.rvalue_temp(Ty::U64, Rvalue::Cast(Operand::Copy(place.clone()), Ty::U64));
        let mark = Rvalue::Binary(BinOp::BitAnd, word.clone(), cint(WATCHED, Ty::U64));
        let mark = lw.rvalue_temp(Ty::U64, mark);
        let p = Rvalue::Binary(BinOp::Sub, word, mark.clone());
        let p = lw.rvalue_temp(Ty::U64, p);
        let p = lw.rvalue_temp(Ty::Ptr, Rvalue::Cast(p, Ty::Ptr));
        let one = lw.watched_alone(def, p.clone(), w);
        let (alone, held) = (lw.new_block(), lw.new_block());
        let (last, done) = (lw.new_block(), lw.new_block());
        lw.branch(one, alone, held);
        lw.switch_to(held);
        let zero = Rvalue::Binary(BinOp::Eq, mark, cint(0, Ty::U64));
        let zero = lw.rvalue_temp(Ty::Bool, zero);
        lw.branch(zero, last, done);
        lw.switch_to(last);
        lw.report_left(def, w);
        lw.goto(done);
        lw.switch_to(alone);
        lw.assign(place.clone(), Rvalue::Use(p.clone()));
        match w {
            Watched::Env | Watched::Replaced => {
                let drop = cfunc(lw.cx.func(Work::EnvDrop(def, targs.to_vec())));
                lw.call_entry(drop, vec![p], vec![Ty::Ptr], Ty::Unit);
            }
            Watched::Cell(field) => {
                let ty = lw.captured_ty(def, field);
                lw.release_cell_ptr(p, ty);
            }
            Watched::Object(field) => {
                let ty = lw.captured_ty(def, field);
                lw.drop_glue(place.clone(), ty);
            }
        }
        lw.assign(place, Rvalue::Use(cint(0, Ty::Ptr)));
        lw.goto(done);
        lw.switch_to(done);
        let kind = match w {
            Watched::Env | Watched::Replaced => "env0".into(),
            Watched::Cell(f) => format!("cell{f}"),
            Watched::Object(f) => format!("object{f}"),
        };
        lw.finish_env_left(def, targs, kind)
    }

    fn finish_env_left(mut self, def: DefId, targs: &[TyId], kind: String) -> Function {
        self.terminate(Terminator::Return(unit()));
        let sym = format!(
            "_Genv_left_{kind}_{}",
            self.cx
                .instance_symbol(&closure_name(self.cx.hir, def), targs)
        );
        self.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// Reports closure `def`, which is another task's now and still in use where it was made.
    fn report_left(&mut self, def: DefId, w: Watched) {
        let changes = self.cx.hir.closure_changes().get(&def);
        let mut changes = changes.into_iter().flat_map(|(_, all)| all);
        let first = match w {
            Watched::Env | Watched::Replaced => changes.next(),
            Watched::Cell(f) | Watched::Object(f) => {
                let name = self.captured(def, f);
                changes.find(|(n, _)| *n == name)
            }
        };
        let Some((name, at)) = first else {
            return;
        };
        let at = (self.cx.locs.as_ref())
            .and_then(|locs| Some(format!(" (at {})", locs.describe(locs.loc(*at)?))))
            .unwrap_or_default();
        let still = match w {
            Watched::Env | Watched::Replaced => "the closure is",
            Watched::Cell(_) | Watched::Object(_) => "the variable is",
        };
        self.panic_msg(&format!(
            "a closure that changes captured `{name}`{at} went to another task, and {still} still held by the task that made it: each would change a copy of its own; let go of it before, or share `{name}` with `shared(...)`"
        ));
    }
}
