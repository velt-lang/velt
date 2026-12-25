//! An async closure that changes a variable it captured, handed to another task while the task that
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
}

/// The bit marking a watched object among what a transfer releases when it ends (std's
/// transfer.velt `WATCHED`): objects are aligned to 8.
const WATCHED: i128 = 1;

/// The key in the transfer map that says an async closure changing something through a closure it
/// captured is among what crosses: no object's address, nor one with [`WATCHED`].
const WATCHING: i128 = 3;

impl<'c, 'h> FnLower<'c, 'h> {
    /// The captured variables async closure `def` changes itself (`Program::closure_changes`);
    /// one it changes through another closure it captured is that closure's to report.
    pub(super) fn changed_captures(
        &mut self,
        def: DefId,
        caps: &[(u32, PassMode, TyId)],
        cells: &[(u32, TyId)],
    ) -> Vec<Watched> {
        let Some(changes) = self.cx.hir.closure_changes().get(&def) else {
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

    /// In the transfer entry, of the environment `env` that goes to the other task (a copy, or
    /// the closure's own): the same for the variables in `left`.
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
            self.watch(def, targs, at, w);
            self.goto(next);
            self.switch_to(next);
        }
    }

    /// In the transfer entry of async closure `def`, which changes something: the closures it
    /// captured, which its transfer hands over next, may be what changes it.
    pub(super) fn watch_captured(&mut self, def: DefId, caps: &[(u32, PassMode, TyId)]) {
        let changes = self.cx.hir.closure_changes().get(&def).is_some();
        if changes && self.cx.fn_def(def).is_async && caps.iter().any(|c| self.cx.reaches_fn(c.2)) {
            let mark = cint(WATCHING, Ty::Ptr);
            self.xfer_record(mark.clone(), mark);
        }
    }

    /// `f`, for async closure `def`; for a plain one only where an async closure that changes
    /// something through it crosses ([`Self::watch_captured`]): one that crosses by itself runs on
    /// a copy.
    fn when_watching(&mut self, def: DefId, f: impl FnOnce(&mut Self)) {
        if self.cx.fn_def(def).is_async {
            return f(self);
        }
        let found = self.temp(Ty::Ptr);
        self.xfer_find(cint(WATCHING, Ty::Ptr), Place::local(found));
        let n = self.cast_to(Operand::Copy(Place::local(found)), Ty::Ptr, Ty::U64);
        let marked = Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64));
        let marked = self.rvalue_temp(Ty::Bool, marked);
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
            Watched::Env | Watched::Cell(_) => self.counted_once(p, false),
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

    /// Holds `p` until the transfer ends and asks then, once for each object.
    fn watch(&mut self, def: DefId, targs: &[TyId], p: Operand, w: Watched) {
        let key = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p.clone(), cint(WATCHED, Ty::I64)),
        );
        let found = self.temp(Ty::Ptr);
        self.xfer_find(key.clone(), Place::local(found));
        let n = self.cast_to(Operand::Copy(Place::local(found)), Ty::Ptr, Ty::U64);
        let seen = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64)),
        );
        let (first, done, now) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(seen, done, first);
        self.switch_to(first);
        match w {
            Watched::Object(field) => {
                let ty = self.captured_ty(def, field);
                self.retain_of(p.clone(), ty);
            }
            Watched::Env | Watched::Cell(_) => self.retain(p.clone()),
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
    /// nothing else holds it, and empties the slot. Else, where the slot is marked ([`WATCHED`]),
    /// leaves it: another watched object may hold this one and be given back next. The transfer
    /// asks again without the mark once no more are, which reports closure `def`.
    pub(in crate::lower) fn build_env_left(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
        w: Watched,
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let slot = lw.new_local(Ty::Ptr, Some("slot".into()));
        let place = proj(&Place::local(slot), Proj::Deref(Ty::Ptr));
        let given = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let word = lw.cast_to(given.clone(), Ty::Ptr, Ty::U64);
        let mark = lw.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, word.clone(), cint(WATCHED, Ty::U64)),
        );
        let p = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, word, mark.clone()));
        let p = lw.cast_to(p, Ty::U64, Ty::Ptr);
        let p = lw.rvalue_temp(Ty::Ptr, Rvalue::Use(p));
        let one = lw.watched_alone(def, p.clone(), w);
        let (alone, held) = (lw.new_block(), lw.new_block());
        lw.branch(one, alone, held);
        lw.switch_to(held);
        let last = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, mark, cint(0, Ty::U64)));
        let (report, later) = (lw.new_block(), lw.new_block());
        lw.branch(last, report, later);
        lw.switch_to(later);
        lw.terminate(Terminator::Return(unit()));
        lw.switch_to(report);
        lw.report_left(def, w);
        lw.goto(alone);
        lw.switch_to(alone);
        // Its drop glue takes the slot with the object's own address.
        lw.assign(place.clone(), Rvalue::Use(p.clone()));
        match w {
            Watched::Env => {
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
        lw.terminate(Terminator::Return(unit()));
        let (kind, field) = match w {
            Watched::Env => ("env", 0),
            Watched::Cell(f) => ("cell", f),
            Watched::Object(f) => ("object", f),
        };
        let sym = format!(
            "_Genv_left_{kind}{field}_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// Reports closure `def`, which is another task's now and still in use where it was made.
    fn report_left(&mut self, def: DefId, w: Watched) {
        let changes = self.cx.hir.closure_changes().get(&def);
        let mut changes = changes.into_iter().flatten();
        let first = match w {
            Watched::Env => changes.next(),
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
            Watched::Env => "the closure is",
            Watched::Cell(_) | Watched::Object(_) => "the variable is",
        };
        self.panic_msg(&format!(
            "an async closure that changes captured `{name}`{at} went to another task, and {still} still held by the task that made it: each would change a copy of its own; let go of it before, or share `{name}` with `shared(...)`"
        ));
    }
}
