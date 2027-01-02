//! A closure that changes a variable it captured, handed to another task while the task that
//! made it still uses the closure or the variable. The other task gets a copy (transfer_env.rs),
//! so a change made on one side is not seen on the other, where in JavaScript both change one
//! variable. The check refuses that where it sees the closure cross (velt_sema
//! `ownership/local_async`); what it can't follow without refusing programs in which nothing crosses
//! it leaves to this report: a value of a dynamic type a task throws or rejects with, which would
//! stand for everything the program throws anywhere, and a function stored in an object or an array
//! through another type it is seen as (#6990, #7121).
//!
//! The question is asked when the transfer ends. The transfer holds the closure's environment and
//! the variables it changes ([`FnLower::watch`]), and once it has released what it copied,
//! one that something else still holds is in use where it was made. Two closures over one variable
//! that cross together, their maker done, share one variable there too, and a closure nothing else
//! holds moves: neither is reported. A closure and what it captured may hold each other (an arrow in a
//! field of its object), so before a report std counts the references without those from what the
//! watched objects themselves lead to (transfer_held.velt), by the trace glue in the descriptor. An arrow
//! in a field of its object that changes only that object is not asked about where it is handed over
//! as what it is (`FnLower::xfer_handed`). What the program gives its own `spawn` is reported as
//! anything else (`FnLower::xfer_given`).
//!
//! The closure's transfer and clone entries say so to std's map with one call each (`xferWatch`),
//! with a static descriptor: which captured variables the closure changes, how a reference to each
//! is given back and what each leads to, and the text of the report. All the rest is std's (std/lang/hooks/transfer_watch.velt),
//! once for the program: a program pays some 200 bytes for each closure that changes something, and
//! one in which nothing leaves its task nothing.

use velt_sema::hir::{DefId, PassMode, TyId, TyKind};

use super::Glue;
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, Cx, FnLower, Work};
use crate::vir::{
    BinOp, Const, FuncId, Local, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator, Ty,
};

// The descriptor (std's transfer_watch_entry.velt `D_*` and `V_*`).
const ASYNC: u64 = 1;
const ALONE: u64 = 2;
const CARRIES: u64 = 4;
const OWN: u64 = 8;
const RING: u64 = 16;
const SELF: u64 = 32;
const COUNT: u64 = 64;
const TRACE: usize = 24;
const VARS: usize = 32;
const VAR_SIZE: usize = 32;
const VAR_TRACE: usize = 24;
const TRACKED: u64 = 1 << 32;
const LOCKED: u64 = 1 << 33;
const CELL: u64 = 1 << 34;
const FROM: u32 = 40;

/// The longest name or place in a report: its length has 16 bits.
const LONGEST: usize = 0xffff;

/// What `Glue::WatchLocked` is asked (std's `HOLD`, `ALONE`, `GIVE`).
const HOLD: i128 = 0;
const ALONE_ASKED: i128 = 1;

/// What a descriptor is, as `Cx::watch_descs` tells them apart: its bytes, and the functions in it by
/// where their address goes.
pub(in crate::lower) type DescKey = (Vec<u8>, Vec<(u32, FuncId)>);

/// A captured variable the closure changes itself.
struct Changed {
    field: u32,
    /// The name of the variable, and where the closure changes it first (`line:column`).
    name: String,
    at: String,
    release: Work,
    /// The trace glue of what is watched; `None` where that leads to nothing.
    trace: Option<Work>,
    flags: u64,
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The descriptor of closure `def`, if a transfer watches it: it changes something, by itself or
    /// (an async one) perhaps through a closure it captured. `ring`: for a copy of one that may lead
    /// back to itself, of which only the variables' cells are reported: the object it captured and
    /// the environment hold each other, so they always look held. The environment is asked about all the
    /// same (std's `V_WITNESS`): where nothing else holds the two, they don't hold the cells either.
    pub(super) fn watched(
        &mut self,
        def: DefId,
        targs: &[TyId],
        caps: &[(u32, PassMode, TyId)],
        cells: &[(u32, TyId)],
        ring: bool,
    ) -> Option<StaticId> {
        let (alone, changes) = self.cx.hir.closure_changes().get(&def).cloned()?;
        if !self.has_xfer() {
            return None;
        }
        // All are in the closure, so in one file.
        let mut file = String::new();
        let texts: Vec<(String, String)> = (changes.into_iter())
            .map(|(name, at)| {
                let at = self.cx.locs.as_ref().and_then(|m| m.loc(at));
                let place = at.and_then(|at| self.cx.described(at));
                let at = match place.as_deref().and_then(split_place) {
                    Some((f, at)) => {
                        file = f.to_string();
                        at.to_string()
                    }
                    None => String::new(),
                };
                (name, at)
            })
            .collect();
        let changed = self.changed_captures(def, caps, cells, &texts);
        let f = self.cx.fn_def(def);
        let is_async = f.is_async && !f.is_generator;
        let carries = is_async && caps.iter().any(|c| self.cx.reaches_fn(c.2));
        // One that changes something changes itself where the variable is its alone, in its
        // environment (#7373): whether that is still held is asked then too.
        let itself = !texts.is_empty();
        if !itself && !carries {
            return None;
        }
        let mut head = changed.len() as u64 * COUNT;
        // An arrow in a field of its object: it changes the task's copy of the object, as a method would.
        let own = alone && !texts.is_empty() && texts.iter().all(|(name, _)| name == "this");
        let flags = [
            (is_async, ASYNC),
            (alone, ALONE),
            (carries, CARRIES),
            (own, OWN),
            (ring, RING),
            (itself, SELF),
        ];
        head |= (flags.iter().filter(|f| f.0)).fold(0, |all, f| all | f.1);
        let env = self.cx.env_agg(def, targs);
        let trace = (self.cx.env_refers(def, targs)).then(|| Work::EnvTrace(def, targs.to_vec()));
        Some((self.cx).watch_desc(head, (env, trace), (&file, &texts), &changed))
    }

    /// The captured variables closure `def` changes itself (`Program::closure_changes`, `texts`);
    /// one it changes through another closure it captured is that closure's to report.
    fn changed_captures(
        &mut self,
        def: DefId,
        caps: &[(u32, PassMode, TyId)],
        cells: &[(u32, TyId)],
        texts: &[(String, String)],
    ) -> Vec<Changed> {
        let text = |lw: &Self, field: u32| {
            let name = lw.captured(def, field);
            texts.iter().find(|(n, _)| *n == name).cloned()
        };
        let mut out = vec![];
        for &(field, _) in cells {
            if let Some((name, at)) = text(self, field) {
                let ty = self.captured_ty(def, field);
                out.push(Changed {
                    field,
                    name,
                    at,
                    release: Work::Glue(Glue::CellRelease, ty),
                    trace: (self.cx.refers(ty)).then_some(Work::Glue(Glue::WeakBoxTrace, ty)),
                    flags: match self.cx.cycle_cell(ty) {
                        true => CELL | TRACKED,
                        false => CELL,
                    },
                });
            }
        }
        for &(field, mode, ty) in caps {
            if mode != PassMode::Owned || !self.cx.counted(ty) {
                continue;
            }
            if let Some((name, at)) = text(self, field) {
                let ty = self.captured_ty(def, field);
                let (glue, flags) = match self.cx.lock_counted(ty) {
                    true => (Glue::WatchLocked, LOCKED),
                    false if self.cx.tracked_class(ty) => (Glue::Drop, TRACKED),
                    false => (Glue::Drop, 0),
                };
                out.push(Changed {
                    field,
                    name,
                    at,
                    release: Work::Glue(glue, ty),
                    trace: (self.cx.object_refers(ty)).then_some(Work::Glue(Glue::Trace, ty)),
                    flags,
                });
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

    fn captured_ty(&mut self, def: DefId, field: u32) -> TyId {
        let f = self.cx.fn_def(def);
        let c = &f.captures[(field - self.cx.env_header(def)) as usize];
        self.sub(f.body.locals[c.inner.0 as usize].ty)
    }

    /// In the transfer entry of a closure, or (`copied`) in its clone entry: says to std's map that
    /// the closure of environment `env`, as the maker has it, is handed over (`xferWatch`).
    pub(super) fn watch(&mut self, env: Local, watched: Option<StaticId>, copied: bool) {
        let Some(d) = watched else { return };
        let d = Operand::Const(Const::Static(d), Ty::Ptr);
        let mut env = Operand::Copy(Place::local(env));
        if copied {
            let marked = Rvalue::Binary(BinOp::PtrAdd, env, cint(1, Ty::I64));
            env = self.rvalue_temp(Ty::Ptr, marked);
        }
        self.xfer_watch(env, d);
    }

    /// Gives up a reference to `env`, a closure's environment that was copied, when the transfer
    /// ends: until then its count and its address stay what the map knows it by.
    pub(super) fn release_env_later(&mut self, env: Operand) {
        let any = self.cx.intern(TyKind::Unit);
        let drop = cfunc(self.cx.func(Work::Glue(Glue::EnvReplaced, any)));
        let deferred = self.xfer_defer(env.clone(), drop);
        let (now, done) = (self.new_block(), self.new_block());
        self.branch(deferred, done, now);
        self.switch_to(now);
        self.release_count(env);
        self.goto(done);
        self.switch_to(done);
    }

    /// `Glue::EnvReplaced` at `slot`: releases the environment there by the entry its header has
    /// (one with properties has std's there, `release_count`).
    pub(super) fn env_replaced_body(&mut self, slot: Local) {
        let place = proj(&Place::local(slot), Proj::Deref(Ty::Ptr));
        let hdr = self.cx.closure_agg();
        let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place)));
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        let drop = proj(&proj(&ep, Proj::Deref(Ty::Agg(hdr))), Proj::Field(0));
        let drop = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(drop)));
        self.call_entry(drop, vec![env], vec![Ty::Ptr], Ty::Unit);
        self.terminate(Terminator::Return(unit()));
    }

    /// `Glue::WatchLocked` at `ask`: the words `{ object, what }` (std's `locked`), of an object of
    /// type `ty` that a lock counts. Counts one reference more, or says in the second word whether
    /// there is one alone, or gives one back.
    pub(super) fn watch_locked_body(&mut self, ask: Local, ty: TyId) {
        let base = Place::local(ask);
        let slot = proj(&base, Proj::Deref(Ty::Ptr));
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(slot.clone())));
        let at = Operand::Copy(base);
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, at, cint(8, Ty::I64)));
        let what = self.operand_place(at, Ty::Ptr);
        let what = proj(&what, Proj::Deref(Ty::U64));
        let asked = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(what.clone())));
        let is = |lw: &mut Self, v: i128| {
            let is = Rvalue::Binary(BinOp::Eq, asked.clone(), cint(v, Ty::U64));
            lw.rvalue_temp(Ty::Bool, is)
        };
        let (hold, other) = (self.new_block(), self.new_block());
        let (alone, give, done) = (self.new_block(), self.new_block(), self.new_block());
        let first = is(self, HOLD);
        self.branch(first, hold, other);
        self.switch_to(hold);
        self.retain_of(p.clone(), ty);
        self.goto(done);
        self.switch_to(other);
        let second = is(self, ALONE_ASKED);
        self.branch(second, alone, give);
        self.switch_to(alone);
        let one = self.unique_of(p, ty);
        self.assign(what, Rvalue::Cast(one, Ty::U64));
        self.goto(done);
        self.switch_to(give);
        self.drop_glue(slot, ty);
        self.goto(done);
        self.switch_to(done);
        self.terminate(Terminator::Return(unit()));
    }
}

impl Cx<'_> {
    /// The static descriptor of a closure with environment `env` (std's `D_*`): its flags, the text
    /// of its first change, the file it is in, and the variables it changes.
    fn watch_desc(
        &mut self,
        head: u64,
        (env, trace): (crate::vir::AggId, Option<Work>),
        (file, texts): (&str, &[(String, String)]),
        changed: &[Changed],
    ) -> StaticId {
        let mut bytes = vec![0u8; VARS + VAR_SIZE * changed.len()];
        let mut made: Vec<(String, usize)> = vec![];
        // The word of a text, for the entry at `from`; each text is there once.
        let mut text = |bytes: &mut Vec<u8>, name: &str, at: &str, from: usize| {
            let (name, at) = (cut(name), cut(at));
            let all = format!("{name}{at}");
            let start = match made.iter().find(|(t, _)| *t == all) {
                Some(&(_, start)) => start,
                None => {
                    let start = bytes.len();
                    bytes.extend_from_slice(all.as_bytes());
                    made.push((all, start));
                    start
                }
            };
            (start - from) as u64 | (name.len() as u64) << 32 | (at.len() as u64) << 48
        };
        put(&mut bytes, 0, head);
        if let Some((name, at)) = texts.first() {
            let word = text(&mut bytes, name, at, 0);
            put(&mut bytes, 8, word);
        }
        let word = text(&mut bytes, file, "", 0);
        put(&mut bytes, 16, word);
        let mut fns = vec![];
        if let Some(t) = trace {
            fns.push((TRACE as u32, self.func(t)));
        }
        for (i, c) in changed.iter().enumerate() {
            let from = VARS + VAR_SIZE * i;
            let offset = self.aggs[env.0 as usize].fields[c.field as usize].1;
            put(
                &mut bytes,
                from + 8,
                u64::from(offset) | c.flags | (from as u64) << FROM,
            );
            let word = text(&mut bytes, &c.name, &c.at, from);
            put(&mut bytes, from + 16, word);
            fns.push((from as u32, self.func(c.release.clone())));
            if let Some(t) = &c.trace {
                fns.push(((from + VAR_TRACE) as u32, self.func(t.clone())));
            }
        }
        let key = (bytes, fns);
        if let Some(&id) = self.watch_descs.get(&key) {
            return id;
        }
        let relocs = (key.1.iter())
            .map(|&(at, f)| (at, Const::Func(f)))
            .collect();
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: key.0.clone(),
            align: 8,
            // Read by whoever is given it, and no type's table, though it names their glue.
            address_free: true,
            relocs,
            ..Default::default()
        });
        self.watch_descs.insert(key, id);
        id
    }
}

/// `path:line:column` as the path and `line:column`.
fn split_place(place: &str) -> Option<(&str, &str)> {
    let (rest, _) = place.rsplit_once(':')?;
    let (file, _) = rest.rsplit_once(':')?;
    Some((file, &place[file.len() + 1..]))
}

/// `v` as the word at `at`.
fn put(bytes: &mut [u8], at: usize, v: u64) {
    bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// The start of `s` that a report has room for.
fn cut(s: &str) -> &str {
    let mut n = s.len().min(LONGEST);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}
