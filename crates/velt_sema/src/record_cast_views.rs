//! A record cast to an object type through `unknown` or `any` (`r as unknown as { p: number }`,
//! #6114) is a view of the record, as an object cast to another layout is one of the object
//! (`crate::view_refusal`): its fields are the record's entries, read and written there. A pair
//! of a record and an object type is one a view works for where each value the type's fields may
//! hold is one the record holds as it is: of a member of its value type, or a primitive for a
//! record of `any` or `unknown`. Any other would be converted at each read.
//!
//! An optional field is an entry that may be missing. A cast whose result is only read once, by a
//! destructuring or a member read (`(r as unknown as X).p`), can't be told from a copy and stays
//! one, and so does one in a program that neither writes to such a value or a record nor looks at
//! the whole of it ([`Ctx::record_casts`]). So does one no view works for; a write to a field of
//! its result, which the record would not see, stops with a `TypeError`
//! ([`Ctx::lost_record_writes`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::view_refusal::Fit;
use crate::visit_ref::{self as visit, Visit};

/// A cast of a record to an object type: the value cast, the record's type and the object type.
#[derive(Clone, Copy)]
struct Cast {
    at: Span,
    from: TyId,
    to: TyId,
    /// The function it is in, and the variable the record is read from.
    f: DefId,
    of: Option<LocalId>,
}

/// A call that is given a record first, as a write to one is.
struct RecordCall {
    at: Span,
    f: DefId,
    of: Option<LocalId>,
}

/// The casts of records in the program's code, and the writes to a field of the result of one:
/// directly, or through the variable it was given to.
struct Casts<'a, 'm> {
    cx: &'a Ctx<'m>,
    all: Vec<Cast>,
    /// Those whose result is read once, by the span of the value cast.
    once: FxHashSet<Span>,
    /// The function being read.
    f: DefId,
    /// The variables that hold one, or (with that field's type) what a field of one holds: a
    /// function's, a module's.
    locals: FxHashMap<(DefId, LocalId), (Cast, Option<TyId>)>,
    globals: FxHashMap<DefId, Cast>,
    /// The variable each captured one of a closure is, in the function that makes the closure.
    captured: FxHashMap<(DefId, LocalId), (DefId, LocalId)>,
    writes: Vec<Write>,
    calls: Vec<RecordCall>,
    /// The loops, and the variables given a record made there.
    loops: Vec<(DefId, Span)>,
    fresh: FxHashSet<(DefId, LocalId)>,
    /// A record is held as an `any` that is no part of a cast: a write through `any` may reach it.
    held: bool,
    /// The records made dynamic by the casts found.
    made: Vec<Span>,
    /// The functions in which other code of the program may run, or that make a closure.
    busy: FxHashSet<DefId>,
    /// The variables given another value.
    assigned: FxHashSet<(DefId, LocalId)>,
    /// The variables used otherwise than by reading a field.
    whole: FxHashSet<(DefId, LocalId)>,
    /// The variables whose field is read, where.
    fields: FxHashSet<(DefId, LocalId, Span)>,
}

/// A write to a field of what a cast gave, or (`below`: that field's type) of what a field of it
/// holds.
struct Write {
    to: Holder,
    below: Option<TyId>,
    at: Span,
}

enum Holder {
    Cast(Cast),
    Local(DefId, LocalId),
    Global(DefId),
}

impl Casts<'_, '_> {
    /// The cast `e` is.
    fn cast(&self, e: &Expr) -> Option<Cast> {
        let mut e = e;
        while let E::WrapSome(x) | E::UnwrapSome(x, _) = &e.kind {
            e = x;
        }
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &e.kind
        else {
            return None;
        };
        let [value] = args.as_slice() else {
            return None;
        };
        let core = |t: TyId| self.cx.ty.opt_payload(t).unwrap_or(t);
        let (from, to) = (core(made_dynamic(value)?), core(e.ty));
        self.cx.view_record(from)?;
        let cast = self.cx.object_impls.views.casts.contains(&value.span);
        (cast && self.cx.view_object(to)).then_some(Cast {
            at: value.span,
            from,
            to,
            f: self.f,
            of: made_from(value).and_then(variable),
        })
    }

    /// Is `l` the hidden variable (`#d0`) a pattern with defaults takes apart
    /// (`body::pattern_defaults`)?
    fn taken_apart(&self, l: LocalId) -> bool {
        let Some(Def::Fn(f)) = &self.cx.defs[self.f.0 as usize] else {
            return false;
        };
        let name = f.body.locals.get(l.0 as usize).map(|l| l.name.as_str());
        name.and_then(|n| n.strip_prefix("#d"))
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    }

    /// What `base` is, as far as it may hold a cast's result.
    fn holder(&self, base: &Expr) -> Option<Holder> {
        let mut e = base;
        while let E::UnwrapSome(x, _) = &e.kind {
            e = x;
        }
        match &e.kind {
            E::Local(l, _) => Some(Holder::Local(self.f, *l)),
            E::Global(d) => Some(Holder::Global(*d)),
            _ => self.cast(base).map(Holder::Cast),
        }
    }

    /// What `base`, or the value it is a part of, is, as [`Self::holder`] has it, with the type of
    /// the field of it that `base` is in.
    fn part_of(&self, base: &Expr) -> Option<(Holder, Option<TyId>)> {
        let (mut e, mut below) = (base, None);
        loop {
            if let Some(h) = self.holder(e) {
                return Some((h, below));
            }
            e = match &e.kind {
                E::Field { base, .. } => {
                    below = Some(e.ty);
                    base
                }
                E::UnwrapSome(x, _) => x,
                _ => return None,
            };
        }
    }

    /// The variable `at` is, or is a closure's capture of.
    fn declared(&self, at: (DefId, LocalId)) -> (DefId, LocalId) {
        let (mut at, mut hops) = (at, 0);
        while let (Some(&up), true) = (self.captured.get(&at), hops < 64) {
            (at, hops) = (up, hops + 1);
        }
        at
    }

    /// Has the copy `c` makes what the write to a record at `at` wrote, or is that write to
    /// another record? It has where the write is over before the cast in each run of the function
    /// they are in, with none to its record in a later run.
    fn over_before(&self, cx: &Ctx, at: Span, c: &Cast) -> bool {
        let Some(w) = self.calls.iter().find(|w| w.at == at) else {
            return false;
        };
        // Two variables, each given a record made there, hold two records.
        let made = |f: DefId, of: Option<LocalId>| {
            let at = self.declared((f, of?));
            let again = self.assigned.iter().any(|a| self.declared(*a) == at);
            (self.fresh.contains(&at) && !again).then_some(at)
        };
        if let (Some(a), Some(b)) = (made(w.f, w.of), made(c.f, c.of)) {
            if a != b {
                return true;
            }
        }
        if w.f != c.f {
            return self.read_undisturbed(c);
        }
        let within = |l: &(DefId, Span), s: Span| l.0 == c.f && l.1.lo <= s.lo && s.hi <= l.1.hi;
        // The program's or a module's top-level statements (`velt_syntax::is_script_main`).
        let once = matches!(&cx.info[c.f.0 as usize], DefInfo::Fn(i) if {
            let name = i.name.rsplit("::").next().unwrap_or("");
            i.name_span.lo == i.name_span.hi && ["main", velt_syntax::SCRIPT_MAIN].contains(&name)
        });
        let own = w.of.is_some() && w.of == c.of;
        w.at.file == c.at.file
            && w.at.hi <= c.at.lo
            && !(self.loops.iter()).any(|l| within(l, w.at) && within(l, c.at))
            && (once || own && made(c.f, c.of).is_some())
    }

    /// Are the fields of `c`'s result all that is read of it, in a function during which no other
    /// code of the program runs? Then no other function writes to the record meanwhile.
    fn read_undisturbed(&self, c: &Cast) -> bool {
        let kept = |(at, (held, _)): (&(DefId, LocalId), &(Cast, Option<TyId>))| {
            (held.at == c.at).then(|| !self.whole.contains(at))
        };
        let read = self.once.contains(&c.at) || self.locals.iter().find_map(kept) == Some(true);
        read && !self.busy.contains(&c.f)
    }

    /// May code of the program run in the call `callee(args)`: any but of std's functions on
    /// primitives and records?
    fn runs_program(&self, callee: &Callee, args: &[Expr]) -> bool {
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

    /// The writes to the result of a cast, or (with the type of its field) to what one of its
    /// fields holds.
    fn written(&self) -> Vec<(Cast, Span, Option<TyId>)> {
        let mut out = vec![];
        for w in &self.writes {
            let cast = match &w.to {
                Holder::Cast(c) => Some((*c, None)),
                Holder::Global(d) => self.globals.get(d).map(|c| (*c, None)),
                Holder::Local(f, l) => {
                    let at = self.declared((*f, *l));
                    self.locals.get(&at).copied()
                }
            };
            out.extend(cast.map(|(c, field)| (c, w.at, field.or(w.below))));
        }
        out
    }
}

/// The type of the value `e` makes dynamic: of the record where one or nothing is (`r as unknown`
/// of an `r: R | null` tests it).
pub(crate) fn made_dynamic(e: &Expr) -> Option<TyId> {
    match &e.kind {
        E::ToDyn { expr, .. } => Some(expr.ty),
        E::If { then, els, .. } => made_dynamic(els).or_else(|| made_dynamic(then)),
        E::Match { arms, .. } => arms.iter().rev().find_map(|a| made_dynamic(&a.body)),
        E::Block(b) => made_dynamic(b.value.as_ref()?),
        _ => None,
    }
}

/// The record a cast's value is, as [`made_dynamic`] has it.
fn made_from(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::ToDyn { expr, .. } => Some(expr),
        _ => None,
    }
}

/// Is `e` an object made there: `new`, or a literal's block, whose value is the variable it gives
/// the new object to?
fn made_there(e: &Expr) -> bool {
    match &e.kind {
        E::New { .. } => true,
        E::Block(b) => {
            let l = b.value.as_ref().and_then(|v| variable(v));
            b.stmts.iter().any(|s| match &s.kind {
                S::Let {
                    local,
                    init: Some(init),
                } => Some(*local) == l && matches!(init.kind, E::New { .. }),
                _ => false,
            })
        }
        _ => false,
    }
}

/// The variable `e` reads.
fn variable(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => variable(args.first()?),
        _ => None,
    }
}

impl Visit for Casts<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.loops.push((self.f, s.span));
        }
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            // A record literal.
            if self.cx.view_record(init.ty).is_some() && made_there(init) {
                self.fresh.insert((self.f, *local));
            }
        }
        match &s.kind {
            S::LetPat { init, .. } => self.once.extend(self.cast(init).map(|c| c.at)),
            S::Let {
                local,
                init: Some(init),
            } => match self.cast(init) {
                // `const { p, s = 2 } = r as unknown as X`: the variable the pattern takes apart.
                Some(c) if self.taken_apart(*local) => {
                    self.once.insert(c.at);
                }
                Some(c) => {
                    self.locals.insert((self.f, *local), (c, None));
                }
                // `const a = o.a`: what a field of one holds.
                None => {
                    let held = match self.part_of(init) {
                        Some((Holder::Cast(c), below)) => below.map(|t| (c, Some(t))),
                        Some((Holder::Local(f, l), below)) => (self.locals.get(&(f, l)))
                            .and_then(|(c, field)| Some((*c, Some(field.or(below)?)))),
                        Some((Holder::Global(d), below)) => {
                            (self.globals.get(&d)).and_then(|c| Some((*c, Some(below?))))
                        }
                        None => None,
                    };
                    self.locals.extend(held.map(|h| ((self.f, *local), h)));
                }
            },
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) | E::Closure(_) => {
                self.busy.insert(self.f);
            }
            E::Call { callee, args } if self.runs_program(callee, args) => {
                self.busy.insert(self.f);
            }
            E::Field { base, .. } => {
                if let E::Local(l, _) = &base.kind {
                    self.fields.insert((self.f, *l, base.span));
                }
            }
            E::Local(l, _) if !self.fields.contains(&(self.f, *l, e.span)) => {
                self.whole.insert((self.f, *l));
            }
            _ => {}
        }
        match &e.kind {
            E::Field { base, .. } => self.once.extend(self.cast(base).map(|c| c.at)),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = &place.kind {
                    self.assigned.insert((self.f, *l));
                }
                if let E::Field { base, .. } = &place.kind {
                    let at = place.span;
                    let write = |(to, below)| Write { to, below, at };
                    self.writes.extend(self.part_of(base).map(write));
                }
            }
            E::Closure(c) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                    let outer = |k: &crate::hir::Capture| ((*c, k.inner), (self.f, k.outer));
                    self.captured.extend(f.captures.iter().map(outer));
                }
            }
            E::ToDyn { expr, .. } => {
                let t = self.cx.ty.opt_payload(expr.ty).unwrap_or(expr.ty);
                let record = self.cx.view_record(t).is_some() || self.cx.has_type_params(t);
                let part = |c: &Span| c.lo <= e.span.lo && e.span.hi <= c.hi;
                self.held |= record && !self.made.iter().any(part);
            }
            _ => {
                if let Some(c) = self.cast(e) {
                    self.made.push(c.at);
                    self.all.push(c);
                }
                if let E::Call { args, .. } = &e.kind {
                    let record = |a: &&Expr| self.cx.view_record(a.ty).is_some();
                    self.calls
                        .extend(args.first().filter(record).map(|a| RecordCall {
                            at: e.span,
                            f: self.f,
                            of: variable(a),
                        }));
                }
            }
        }
    }
}

impl Ctx<'_> {
    /// The value type of the record with string keys `t` is.
    pub(crate) fn view_record(&self, t: TyId) -> Option<TyId> {
        let (k, v) = self.record_type_args(t)?;
        (k == self.ty.str_ && !self.has_type_params(v)).then_some(v)
    }

    /// Notes those of `Views::records` as looked at (`Views::looked`) that a copy of the record may
    /// differ from: the program may write to the record after it cast it, itself or through `any`.
    pub(crate) fn note_written_records(&mut self, record_writes: &[(TyId, Span)], dynamic: bool) {
        if self.object_impls.views.records.is_empty() {
            return;
        }
        let own = |at: &Span| !self.modules.iter().any(|m| m.is_std && m.file == at.file);
        let at: Vec<Span> = record_writes.iter().map(|w| w.1).filter(own).collect();
        if at.is_empty() && !dynamic {
            return;
        }
        let found = self.find_record_casts();
        let late =
            |c: &&Cast| dynamic && found.held || at.iter().any(|&w| !found.over_before(self, w, c));
        let looked: Vec<TyId> = found.all.iter().filter(late).map(|c| c.to).collect();
        self.object_impls.views.looked.extend(looked);
    }

    /// The pairs of a record and the object type the program casts it to, where the result is
    /// kept or written to and the program could tell a copy from the record (module docs).
    pub(crate) fn record_casts(&mut self) -> Vec<(TyId, TyId)> {
        let found = self.find_record_casts();
        let written = found.written();
        let mut casts: Vec<(TyId, TyId, bool)> = vec![];
        for c in &found.all {
            let direct = written.iter().any(|w| w.0.at == c.at);
            if direct || !found.once.contains(&c.at) {
                casts.push((c.from, c.to, direct));
            }
        }
        let views = &self.object_impls.views;
        // One through `any`, or of a record: [`Self::note_written_records`].
        let writes: Vec<_> = (views.writes.iter().filter(|w| !w.2))
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        let mut out = vec![];
        for (from, to, direct) in casts {
            let told = direct
                || self.object_impls.views.looked.contains(&to)
                || self.holds_written(to, &writes);
            if told && !out.contains(&(from, to)) {
                out.push((from, to));
            }
        }
        out
    }

    /// Did this round find writes to a copy of a record a cast made, where no view works for it?
    /// They stop with a `TypeError` in the next (`FnCx::lost_record_write`). Not in a program
    /// whose every conversion of a dynamic value makes a view.
    pub(crate) fn lost_record_writes(&mut self, lost: &mut Vec<Span>) -> bool {
        if self.object_impls.views.targets.is_empty() || self.program_constructs_proxies() {
            return false;
        }
        let accepted = &self.object_impls.views.accepted;
        let before = lost.len();
        let mut found = self.find_record_casts().written();
        found.retain(|(c, at, _)| !accepted.contains(&(c.from, c.to)) && !lost.contains(at));
        for (c, at, field) in found {
            // What a field holds is the record's own where the record holds it as it is; from a
            // record of `any` it is converted, which gives the object itself where it is one.
            let shared = field.is_some_and(|t| match self.view_record(c.from) {
                Some(v) => self.dynamic(v).is_some() || self.record_holds(v, t, true),
                None => true,
            });
            if !shared && !lost.contains(&at) {
                lost.push(at);
            }
        }
        lost.len() > before
    }

    fn find_record_casts(&self) -> Casts<'_, '_> {
        let mut out = Casts {
            cx: self,
            all: vec![],
            once: FxHashSet::default(),
            f: DefId(0),
            locals: FxHashMap::default(),
            globals: FxHashMap::default(),
            captured: FxHashMap::default(),
            writes: vec![],
            calls: vec![],
            loops: vec![],
            fresh: FxHashSet::default(),
            held: false,
            made: vec![],
            // The function the constants' initializers are taken to be in.
            busy: FxHashSet::from_iter([DefId(0)]),
            assigned: FxHashSet::default(),
            whole: FxHashSet::default(),
            fields: FxHashSet::default(),
        };
        let own = |i: &usize| !std_def(self, DefId(*i as u32));
        for i in (0..self.defs.len()).filter(own) {
            if let Some(Def::Global(g)) = &self.defs[i] {
                let held = out.cast(&g.init).map(|c| (DefId(i as u32), c));
                out.globals.extend(held);
                visit::expr(&g.init, &mut out);
            }
        }
        for i in (0..self.defs.len()).filter(own) {
            if let Some(Def::Fn(f)) = &self.defs[i] {
                out.f = DefId(i as u32);
                if f.is_generator {
                    out.busy.insert(out.f);
                }
                visit::block(&f.body.block, &mut out);
            }
        }
        out
    }

    /// The fields of object type `to` as entries of a record of `v` (`Ctx::view_fits`); `None`
    /// where one doesn't fit.
    pub(crate) fn record_fits(&mut self, v: TyId, to: TyId) -> Option<Vec<(String, TyId, Fit)>> {
        let mut out = vec![];
        for (name, want, _) in self.view_fields(to)? {
            if !self.record_holds(v, want, true) {
                return None;
            }
            out.push((name, v, Fit::Checked(None)));
        }
        (!out.is_empty()).then_some(out)
    }

    /// May field `name` of an object of type `to` be read as that of `fields`, a type's the object
    /// may be held at? What is written there otherwise the record checks as it runs.
    pub(crate) fn seen_as(
        &mut self,
        to: TyId,
        fields: &[(String, TyId, bool)],
        name: &str,
    ) -> bool {
        let of = |fs: &[(String, TyId, bool)]| fs.iter().find(|f| f.0 == name).map(|f| f.1);
        let own = self.view_fields(to).and_then(|fs| of(&fs));
        match (own, of(fields)) {
            (Some(own), Some(at)) => self.record_holds(at, own, true),
            // The write is of a key known only as it runs.
            _ => true,
        }
    }

    /// Is each value of type `t` one a record of `v` holds as it is? `missing`: or `undefined`,
    /// which a missing entry reads as.
    pub(crate) fn record_holds(&mut self, v: TyId, t: TyId, missing: bool) -> bool {
        let core = self.ty.opt_payload(t).unwrap_or(t);
        let dynamic = self.dynamic(v).is_some();
        if let (Some(n), false) = (self.ty.nothing_of(t), dynamic) {
            let has = self.ty.nothing_of(v);
            let null = !n.has_null() || has.is_some_and(|h| h.has_null());
            let undefined = !n.has_undefined() || missing || has.is_some_and(|h| h.has_undefined());
            if !null || !undefined {
                return false;
            }
        }
        let held = self.ty.opt_payload(v).unwrap_or(v);
        let of = self.union_members(held).unwrap_or_else(|| vec![held]);
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        members.into_iter().all(|m| match dynamic {
            true => matches!(
                self.ty.kind(m),
                TyKind::Str | TyKind::Bool | TyKind::Float(_) | TyKind::Literal(_)
            ),
            false => of
                .iter()
                .any(|&h| self.one_type(h, m) || self.holds_literals_of(h, m)),
        })
    }
}
