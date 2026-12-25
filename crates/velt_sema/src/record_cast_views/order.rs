//! Has the copy a cast of a record makes what was written to the record? It has where each write
//! is over before the cast, or goes to another record: two literals make two records, whichever
//! variables, functions and module constants they go through. A write of a kind not known here
//! counts as one after the cast.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::unseen::{holds, STEPS};
use super::{variable, Cast, Casts};
use crate::any_iface_sites::std_def;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, TyKind};

/// The function the constants' initializers are taken to be in: no program's.
pub(super) const CONSTANTS: DefId = DefId(u32::MAX);
/// The one the fields' defaults are, which run for each object.
pub(super) const FIELDS: DefId = DefId(u32::MAX - 1);

/// Where a record comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Source {
    Var(Var),
    /// What a call of this function returns.
    Call(DefId),
    /// What a call of the arrow function this variable holds returns.
    Arrow(Var),
    /// A literal, there.
    New(Span),
    Other,
}

/// A variable of a function, or of a module.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Var {
    Local(DefId, LocalId),
    Global(DefId),
}

/// A call that is given a record first, as a write to one is.
pub(super) struct RecordCall {
    pub(super) at: Span,
    pub(super) f: DefId,
    pub(super) of: Source,
}

/// The writes to records that a copy may lack ([`Casts::writes_after`]).
#[derive(Default)]
pub(super) struct Writes<'c> {
    /// One is of a kind not known here.
    unknown: bool,
    /// Those of each function (`Casts::run`), with the literal that makes the record written
    /// ([`Casts::literal`]).
    by_run: FxHashMap<DefId, Vec<(&'c RecordCall, Option<Source>)>>,
    /// The functions with a write to the record of each literal, or to one not known; `None`: with
    /// any.
    runs: FxHashMap<Option<Option<Source>>, FxHashSet<DefId>>,
}

impl Casts<'_, '_> {
    /// Where the record `e` comes from.
    pub(super) fn source(&self, e: &Expr) -> Source {
        if self.new_record(e, STEPS) {
            return Source::New(e.span);
        }
        match (variable(e), global(e), &e.kind) {
            (Some(l), ..) => Source::Var(Var::Local(self.f, l)),
            (_, Some(d), _) => Source::Var(Var::Global(d)),
            (
                ..,
                E::Call {
                    callee: Callee::Def(d, _),
                    ..
                },
            ) if !std_def(self.cx, *d) => Source::Call(*d),
            (
                ..,
                E::Call {
                    callee: Callee::Indirect(f),
                    ..
                },
            ) => match (variable(f), global(f)) {
                (Some(l), _) => Source::Arrow(Var::Local(self.f, l)),
                (_, Some(d)) => Source::Arrow(Var::Global(d)),
                _ => Source::Other,
            },
            _ => Source::Other,
        }
    }

    pub(super) fn var(&self, v: Var) -> Var {
        match v {
            Var::Local(f, l) => {
                let (f, l) = self.declared((f, l));
                Var::Local(f, l)
            }
            v => v,
        }
    }

    /// The literal that makes each record of `s`: the variable it is given to, or itself. Two of
    /// them make two records. `None`: not known.
    pub(super) fn literal(&self, s: Source, hops: u32) -> Option<Source> {
        crate::check_work::add_record_order_steps(1);
        match s {
            Source::New(_) => Some(s),
            Source::Var(v) => {
                let v = self.var(v);
                let (_, from) = *self.given.get(&v)?;
                if self.by.assigned.contains(&v) {
                    return None;
                }
                match from {
                    Source::New(_) => Some(Source::Var(v)),
                    from => self.literal(from, hops.checked_sub(1)?),
                }
            }
            Source::Call(d) => {
                let hops = hops.checked_sub(1)?;
                let known = self.by.literals.borrow().get(&(d, hops)).copied();
                if let Some(known) = known {
                    return known;
                }
                let all = self.returned.get(&d).map_or(&[][..], Vec::as_slice);
                let mut all = all.iter().map(|s| self.literal(s.0, hops));
                let first = all.next().flatten();
                let one = first.filter(|_| all.all(|s| s == first));
                self.by.literals.borrow_mut().insert((d, hops), one);
                one
            }
            Source::Arrow(v) => self.literal(Source::Call(self.arrow(v)?), hops),
            Source::Other => None,
        }
    }

    /// The function the variable `v`, never given another, holds.
    pub(super) fn arrow(&self, v: Var) -> Option<DefId> {
        let v = self.var(v);
        (self.arrows.get(&v).copied()).filter(|_| !self.by.assigned.contains(&v))
    }

    /// Is the write `w` over before anything but its function's reads and writes of entries has
    /// the record, a new one there?
    pub(super) fn before_shared(&self, w: &RecordCall) -> bool {
        let Source::Var(v) = w.of else {
            return false;
        };
        let v = self.var(v);
        let (Var::Local(f, _), Some(Source::Var(own))) = (v, self.literal(w.of, 0)) else {
            return false;
        };
        let Some((made, _)) = self.given.get(&v).filter(|_| own == v && f == w.f) else {
            return false;
        };
        let loops = self.by.loops.get(&f).map_or(&[][..], Vec::as_slice);
        let uses = self.by.shared.get(&v).map_or(&[][..], Vec::as_slice);
        crate::check_work::add_record_order_steps((uses.len() * (1 + loops.len())) as u64);
        uses.iter().all(|&(at_f, at)| {
            let again = (loops.iter()).any(|&l| holds(l, w.at) && holds(l, at) && !holds(l, *made));
            at_f == f && at.file == w.at.file && w.at.hi <= at.lo && !again
        })
    }

    /// The writes at `at` that may come after a cast of their record: the others are over before the
    /// record is shared, whichever cast.
    pub(super) fn writes_after(&self, at: Vec<Span>) -> Writes<'_> {
        let mut out = Writes::default();
        for at in at {
            let call = self.by.calls.get(&at).map(|&i| &self.calls[i]);
            match call.filter(|_| !self.defines) {
                Some(w) if self.before_shared(w) => {}
                Some(call) => {
                    let (of, run) = (self.literal(call.of, 8), self.run(call.f));
                    out.runs.entry(None).or_default().insert(run);
                    out.runs.entry(Some(of)).or_default().insert(run);
                    out.by_run.entry(run).or_default().push((call, of));
                }
                None => out.unknown = true,
            }
        }
        out
    }

    /// The function `f`, or [`CONSTANTS`] for what runs once: the program's or a module's top-level
    /// statements (`velt_syntax::is_script_main`), and the initializers of its constants.
    fn run(&self, f: DefId) -> DefId {
        let once = matches!(self.cx.info.get(f.0 as usize), Some(DefInfo::Fn(i)) if {
            let name = i.name.rsplit("::").next().unwrap_or("");
            let made = i.name_span.lo == i.name_span.hi;
            made && ["main", velt_syntax::SCRIPT_MAIN].contains(&name)
        });
        if once {
            CONSTANTS
        } else {
            f
        }
    }

    /// May one of `writes` write to the record of the cast `c` what the copy `c` makes lacks? Not one
    /// to another record, nor one that is over before the cast in each run of the statements they
    /// are in ([`Self::writes_after`] leaves out one that is over before the record is shared).
    pub(super) fn written_after(&self, writes: &Writes<'_>, c: &Cast) -> bool {
        if writes.unknown {
            return true;
        }
        let (literal, run) = (self.literal(c.of, 8), self.run(c.f));
        // Those of other functions, which may run at any time.
        let elsewhere = |of: Option<Option<Source>>| {
            let runs = writes.runs.get(&of);
            runs.is_some_and(|r| r.len() > usize::from(r.contains(&run)))
        };
        let other = match literal {
            Some(_) => elsewhere(Some(None)) || elsewhere(Some(literal)),
            None => elsewhere(None),
        };
        if other && !self.read_undisturbed(c) {
            return true;
        }
        let once = run == CONSTANTS;
        let here = writes.by_run.get(&run).map_or(&[][..], Vec::as_slice);
        here.iter().any(|&(w, of)| {
            crate::check_work::add_record_order_steps(1);
            if literal.is_some() && of.is_some() && literal != of {
                return false;
            }
            let own = w.of == c.of && matches!(of, Some(Source::Var(_)));
            let loops = self.by.loops.get(&w.f).map_or(&[][..], Vec::as_slice);
            let over = w.at.file == c.at.file
                && w.at.hi <= c.at.lo
                && !(loops.iter()).any(|&l| holds(l, w.at) && holds(l, c.at))
                && (once || own);
            !over
        })
    }

    /// Are the fields of `c`'s result all that is read of it, in a function during which no other
    /// code of the program runs? Then no other function writes to the record meanwhile.
    pub(super) fn read_undisturbed(&self, c: &Cast) -> bool {
        let kept = self.by.kept.get(&c.at).map_or(&[][..], Vec::as_slice);
        let read = self.once.contains(&c.at)
            || !kept.is_empty() && kept.iter().all(|at| !self.whole.contains(at));
        read && !self.busy.contains(&c.f)
    }

    /// Notes the uses of a variable's record (`shared`, `receivers`).
    pub(super) fn note_shared(&mut self, e: &Expr) {
        let var = match &e.kind {
            E::Call { args, .. } => {
                // The record whose entry is read or written.
                let of = args.first().filter(|a| self.cx.view_record(a.ty).is_some());
                if let Some(a) = of.filter(|_| self.entry_method(e)) {
                    self.receivers.insert((self.f, a.span));
                    if let Source::Var(v) = self.source(a) {
                        self.entries.push((v, self.f, e.span));
                    }
                }
                return;
            }
            E::Closure(c) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                    let outer = f.captures.iter().map(|k| Var::Local(self.f, k.outer));
                    self.shared.extend(outer.map(|v| (v, self.f, e.span)));
                }
                return;
            }
            E::Local(l, _) => Var::Local(self.f, *l),
            E::Global(d) => Var::Global(*d),
            _ => return,
        };
        let record = self.cx.view_record(e.ty).is_some();
        if record && !self.receivers.contains(&(self.f, e.span)) {
            self.shared.push((var, self.f, e.span));
        }
    }

    /// The method of `Record` `e` calls.
    fn record_method<'e>(&'e self, e: &Expr) -> Option<&'e str> {
        let E::Call {
            callee: Callee::Def(d, _),
            ..
        } = &e.kind
        else {
            return None;
        };
        let Some(DefInfo::Fn(i)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (class, method) = i.name.rsplit_once('.')?;
        (std_def(self.cx, *d) && class.ends_with("::Record")).then_some(method)
    }

    /// Is `e` a read, a write or a delete of an entry of a record? What another function of std's is
    /// given may hold it.
    fn entry_method(&self, e: &Expr) -> bool {
        self.record_method(e).is_some_and(|m| {
            [
                velt_common::std_key!(record_get),
                velt_common::std_key!(record_at),
                velt_common::std_key!(record_set),
                velt_common::std_key!(record_delete),
            ]
            .contains(&m)
        })
    }

    /// Notes a call that defines a property on a record: its reads and writes may run code of the
    /// program then (`defines`).
    pub(super) fn note_defined(&mut self, e: &Expr) {
        self.defines |= self
            .record_method(e)
            .is_some_and(|m| m.contains("recordDefine"));
    }

    /// May code of the program run in the call `callee(args)`: any but of std's functions on
    /// primitives and records?
    pub(super) fn runs_program(&self, callee: &Callee, args: &[Expr]) -> bool {
        let plain = |a: &Expr| {
            let t = self.cx.ty.opt_payload(a.ty).unwrap_or(a.ty);
            let primitive = matches!(
                self.cx.ty.kind(t),
                TyKind::Str | TyKind::Bool | TyKind::Float(_) | TyKind::Int(_) | TyKind::Literal(_)
            );
            primitive || self.cx.view_record(t).is_some()
        };
        match callee {
            Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share) => false,
            Callee::Def(d, _) => !std_def(self.cx, *d) || !args.iter().all(plain),
            _ => true,
        }
    }
}

/// The module variable `e` reads.
pub(super) fn global(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Global(d) => Some(*d),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => global(args.first()?),
        _ => None,
    }
}
