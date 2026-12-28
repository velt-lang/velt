//! A record cast to an object type through `unknown` or `any` (`r as unknown as { p: number }`,
//! #6114) is a view of the record, as an object cast to another layout is one of the object
//! (`crate::view_refusal`): its fields are the record's entries, read and written there. A pair
//! of a record and an object type is one a view works for where each value the type's fields may
//! hold is one the record holds as it is: of a member of its value type, or for a record of `any` or
//! `unknown` one read in place (`crate::view_refusal`, open_records.rs). Any other would be converted
//! at each read.
//!
//! An optional field is an entry that may be missing. A cast whose result is only read once, by a
//! destructuring or a member read (`(r as unknown as X).p`), can't be told from a copy and stays
//! one, and so does one in a program that neither writes to such a value or a record nor looks at
//! the whole of it ([`Ctx::record_casts`]). So does one no view works for; a write to a field of
//! its result, which the record would not see, stops with a `TypeError`
//! ([`Ctx::lost_record_writes`]), unless nothing looks at the record again (unseen.rs).

mod held;
mod index;
mod looks;
mod objects;
mod order;
mod own_code;
mod reads;
mod unseen;
mod unseen_objects;

pub(crate) use self::unseen_objects::UnseenCasts;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use self::index::Index;
use self::order::{RecordCall, Source, Var, CONSTANTS, FIELDS};
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, PatKind, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::object_copies::holders::Holders;
use crate::object_copies::Write;
use crate::view_refusal::Fit;
use crate::visit_ref::{self as visit, Visit};

/// A cast of a record to an object type: the value cast, the record's type and the object type.
#[derive(Clone, Copy)]
struct Cast {
    at: Span,
    from: TyId,
    to: TyId,
    /// The function it is in, and where the record comes from.
    f: DefId,
    of: Source,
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
    /// The variables a cast to a union puts its value in to test it, that hold a record: its type,
    /// and where it comes from.
    tested: FxHashMap<(DefId, LocalId), (TyId, Source)>,
    /// The variables that hold one, or (with that field's type) what a field of one holds: a
    /// function's, a module's.
    locals: FxHashMap<(DefId, LocalId), (Cast, Option<TyId>)>,
    globals: FxHashMap<DefId, Cast>,
    /// The variable each captured one of a closure is, in the function that makes the closure.
    captured: FxHashMap<(DefId, LocalId), (DefId, LocalId)>,
    writes: Vec<FieldWrite>,
    calls: Vec<RecordCall>,
    loops: Vec<(DefId, Span)>,
    /// What the variables that hold records are given where they are declared.
    given: FxHashMap<Var, (Span, Source)>,
    /// The arrow functions variables hold.
    arrows: FxHashMap<Var, DefId>,
    /// Where such a variable is used otherwise than to read or write its record's entries.
    shared: Vec<(Var, DefId, Span)>,
    /// Where the entries of a variable's record are read or written.
    receivers: FxHashSet<(DefId, Span)>,
    entries: Vec<(Var, DefId, Span)>,
    /// The variables given the record another holds, and where that is read (reads.rs).
    names: FxHashMap<Var, (Var, Span)>,
    /// What each function returns, where.
    returned: FxHashMap<DefId, Vec<(Source, Span)>>,
    /// The program defines a property on a record.
    defines: bool,
    /// A record is held as an `any` that is no part of a cast: a write through `any` may reach it.
    held: bool,
    /// The types of the objects whose fields the program writes.
    wrote: FxHashSet<TyId>,
    /// The records made dynamic, but for those of a cast already known then.
    dynamic: Vec<Span>,
    /// The functions in which other code of the program may run, or that make a closure.
    busy: FxHashSet<DefId>,
    /// The variables given another value.
    assigned: Vec<Var>,
    /// The variables used otherwise than by reading a field.
    whole: FxHashSet<(DefId, LocalId)>,
    /// The expressions a field is read of, and the variables and casts of which a field that
    /// holds an object, an array or the like is used itself.
    bases: FxHashSet<Span>,
    /// The casts a field is read of where they are.
    read_casts: FxHashSet<Span>,
    parts: Vec<Holder>,
    /// The variables whose field is read, where.
    fields: FxHashSet<(DefId, LocalId, Span)>,
    /// The above by what they are asked for, once all is read.
    by: Index,
}

/// A write to a field of what a cast gave, or (`below`: that field's type) of what a field of it
/// holds.
struct FieldWrite {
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
        let (from, of) = match made_dynamic(value) {
            Some(t) => (
                t,
                made_from(value).map_or(Source::Other, |e| self.source(e)),
            ),
            None => *self.tested.get(&(self.f, variable(value)?))?,
        };
        let (from, to) = (core(from), core(e.ty));
        self.cx.view_record(from)?;
        let cast = self.cx.object_impls.views.casts.contains(&value.span);
        (cast && self.cx.view_object(to)).then_some(Cast {
            at: value.span,
            from,
            to,
            f: self.f,
            of,
        })
    }

    /// Is `l` the hidden variable (`#d0`) a pattern with defaults takes apart
    /// (`body::pattern_defaults`)?
    fn taken_apart(&self, l: LocalId) -> bool {
        let Some(Some(Def::Fn(f))) = self.cx.defs.get(self.f.0 as usize) else {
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

    /// Is nothing used of `c`'s result but primitives its fields, and those of the objects in
    /// them, hold?
    fn read_to_values(&self, c: &Cast) -> bool {
        let kept = self.by.kept.get(&c.at).map_or(&[][..], Vec::as_slice);
        let held = matches!(kept, [at] if !self.whole.contains(at));
        // Read where it is: `(r as unknown as X).a.z`.
        !self.by.parts.contains(&c.at) && (self.read_casts.contains(&c.at) || held)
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

/// Are the values of type `t` primitives (or nothing)?
fn plain(cx: &Ctx, t: TyId) -> bool {
    let core = cx.ty.opt_payload(t).unwrap_or(t);
    matches!(
        cx.ty.kind(core),
        TyKind::Str
            | TyKind::Bool
            | TyKind::Float(_)
            | TyKind::Int(_)
            | TyKind::Literal(_)
            | TyKind::Unit
    )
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
            if let E::Closure(c) = init.kind {
                self.arrows.insert(Var::Local(self.f, *local), c);
            }
            if self.cx.view_record(init.ty).is_some() {
                let given = (s.span, self.source(init));
                self.given.insert(Var::Local(self.f, *local), given);
                self.note_name(*local, init);
            }
            if let (Some(t), Some(e)) = (made_dynamic(init), made_from(init)) {
                let of = self.source(e);
                self.tested.insert((self.f, *local), (t, of));
            }
        }
        match &s.kind {
            S::Expr(e) => self.note_unused(e),
            S::Return(Some(e)) => {
                let of = self.returned_source(e);
                self.returned.entry(self.f).or_default().push((of, e.span));
            }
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
        // `"k" in r`: the test binds the record.
        if let E::Match { scrutinee, arms } = &e.kind {
            for a in arms {
                if let PatKind::Binding(l, _) = a.pat.kind {
                    self.note_name(l, scrutinee);
                }
            }
        }
        self.note_shared(e);
        self.note_defined(e);
        match &e.kind {
            E::Await(_) | E::Closure(_) => {
                self.busy.insert(self.f);
            }
            E::Call { callee, args } if self.runs_program(callee, args) => {
                self.busy.insert(self.f);
            }
            E::Field { base, .. } => {
                let mut of = &**base;
                while let E::UnwrapSome(x, _) = &of.kind {
                    of = x;
                }
                self.bases.insert(of.span);
                if let E::Local(l, _) = &of.kind {
                    self.fields.insert((self.f, *l, of.span));
                }
                if !self.bases.contains(&e.span) && !plain(self.cx, e.ty) {
                    self.parts.extend(self.part_of(base).map(|p| p.0));
                }
            }
            E::Local(l, _) if !self.fields.contains(&(self.f, *l, e.span)) => {
                self.whole.insert((self.f, *l));
            }
            _ => {}
        }
        match &e.kind {
            E::Field { base, .. } => {
                let c = self.cast(base).map(|c| c.at);
                self.once.extend(c);
                self.read_casts.extend(c);
            }
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                match &place.kind {
                    E::Local(l, _) => self.assigned.push(Var::Local(self.f, *l)),
                    E::Global(d) => self.assigned.push(Var::Global(*d)),
                    _ => {}
                }
                if let E::Field { base, .. } = &place.kind {
                    let t = self.cx.ty.opt_payload(base.ty).unwrap_or(base.ty);
                    self.wrote.insert(t);
                    let at = place.span;
                    let write = |(to, below)| FieldWrite { to, below, at };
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
                if record {
                    self.dynamic.push(e.span);
                }
            }
            _ => {
                if let Some(c) = self.cast(e) {
                    self.all.push(c);
                }
                if let E::Call { args, .. } = &e.kind {
                    let record = |a: &&Expr| self.cx.view_record(a.ty).is_some();
                    self.calls
                        .extend(args.first().filter(record).map(|a| RecordCall {
                            at: e.span,
                            f: self.f,
                            of: self.source(a),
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
    pub(crate) fn note_written_records(&mut self, record_writes: &[(TyId, Span)], all: &[Write]) {
        if self.object_impls.views.records.is_empty() {
            return;
        }
        let std: FxHashSet<_> = (self.modules.iter().filter(|m| m.is_std))
            .map(|m| m.file)
            .collect();
        let own = |at: &Span| !std.contains(&at.file);
        // `Write::view`: of a record, in `record_writes` as well.
        let dynamic = (all.iter()).any(|w| w.dynamic && !w.view && own(&w.span));
        let at: Vec<Span> = record_writes.iter().map(|w| w.1).filter(own).collect();
        if at.is_empty() && !dynamic {
            return;
        }
        let found = self.find_record_casts();
        let writes = found.writes_after(at);
        let late = |c: &&Cast| dynamic && found.held || found.written_after(&writes, c);
        let late: Vec<(Span, TyId)> = (found.all.iter().filter(late))
            .map(|c| (c.at, c.to))
            .collect();
        let views = &mut self.object_impls.views;
        views.looked.extend(late.iter().map(|c| c.1));
        views.late = late.into_iter().map(|c| c.0).collect();
    }

    /// The pairs of a record and the object type the program casts it to, where the result is
    /// kept or written to and the program could tell a copy from the record (module docs).
    pub(crate) fn record_casts(&mut self) -> Vec<(TyId, TyId)> {
        let mut out = self.held_record_casts();
        if self.object_impls.views.records.is_empty() {
            return out;
        }
        let found = self.find_record_casts();
        let written: FxHashSet<Span> = found.written().iter().map(|w| w.0.at).collect();
        let mut casts: Vec<(TyId, TyId, bool)> = vec![];
        for c in &found.all {
            let direct = written.contains(&c.at);
            if direct || !found.once.contains(&c.at) {
                casts.push((c.from, c.to, direct));
            }
        }
        let views = &self.object_impls.views;
        // One through `any`, or of a record: [`Self::note_written_records`].
        let writes: Vec<_> = (views.writes.iter().filter(|w| !w.2))
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        let mut told_in = Holders::default();
        for (from, to, direct) in casts {
            let told = direct
                || self.object_impls.views.looked.contains(&to)
                || self.holds_written(to, &writes, &mut told_in);
            if told && !out.contains(&(from, to)) {
                out.push((from, to));
            }
        }
        out
    }

    /// Are the values of a field of type `t` primitives, also of a union of them?
    fn plain_field(&mut self, t: TyId) -> bool {
        let core = self.ty.opt_payload(t).unwrap_or(t);
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        members.into_iter().all(|m| plain(self, m))
    }

    /// The casts that make a copy of a record where the program could tell it from the record, by
    /// the span of the value cast.
    fn told_record_copies(&mut self) -> Vec<Span> {
        let found = self.find_record_casts();
        let (all, once) = (found.all.clone(), found.once.clone());
        let wrote = found.wrote.clone();
        let read: FxHashSet<Span> = (all.iter().filter(|c| found.read_to_values(c)))
            .map(|c| c.at)
            .collect();
        let unseen: FxHashSet<Span> = (all.iter().filter(|c| found.unseen(c)))
            .map(|c| c.at)
            .collect();
        let views = &self.object_impls.views;
        // Those noted (setters, generic code, through `any`), and those of what a record's entry
        // holds, which are not.
        let mut writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        writes.extend(wrote.into_iter().map(|t| (Some(t), String::new())));
        let (mut out, mut told_in) = (vec![], Holders::default());
        let late: FxHashSet<Span> = views.late.iter().copied().collect();
        for c in all {
            let views = &self.object_impls.views;
            let told = late.contains(&c.at) || views.looked.contains(&c.to);
            if views.accepted.contains(&(c.from, c.to)) {
                continue;
            }
            // A field that is converted holds an object of its own in the copy.
            let of = self.view_record(c.from);
            let fields = self.view_fields(c.to).unwrap_or_default();
            let converted = of.is_some_and(|v| {
                fields.iter().any(|f| {
                    !self.plain_field(f.1)
                        && (self.dynamic(v).is_some() || !self.record_holds(v, f.1, true))
                })
            });
            if (once.contains(&c.at) || unseen.contains(&c.at)) && !converted {
                continue;
            }
            // Followed no further than the variable it is given to.
            if converted && !read.contains(&c.at) {
                out.push(c.at);
                continue;
            }
            let written = self.holds_written(c.to, &writes, &mut told_in)
                || converted && of.is_some_and(|v| self.holds_written(v, &writes, &mut told_in));
            if told || written {
                out.push(c.at);
            }
        }
        out
    }

    /// A cast of a record that is no view builds a copy from the entries, which takes what a program
    /// that reads members of an `any` has; without it lowering stops the program there. Is that to
    /// be had in the next round? Then each cast that makes a copy the program could tell stops
    /// (`FnCx::stopped_record_cast`), as all of them do otherwise. So it is for a record held as an
    /// `any` ([`Self::held_copies`]).
    pub(crate) fn build_records(&mut self, assumed: &mut crate::body::lazy_std::Assumed) -> bool {
        let views = &self.object_impls.views;
        // What only conversions of objects with more fields brought (`Views::fills`) is no such
        // program's.
        let built = views.built || !views.fills.is_empty() || !self.any.is_some_and(|a| a.members);
        if !self.copies_checked {
            return false;
        }
        let direct = !views.records.is_empty() && built;
        let held =
            !assumed.records_built && !(assumed.views && !assumed.no_views) && self.held_copies();
        if !direct && !held {
            return false;
        }
        let mut told = match direct {
            true => self.told_record_copies(),
            false => vec![],
        };
        told.retain(|at| !assumed.record_stopped.contains(at));
        if assumed.records_built && told.is_empty() {
            return false;
        }
        assumed.records_built = true;
        assumed.record_stopped.extend(told);
        true
    }

    /// Did this round find writes to a copy of a record a cast made, where no view works for it?
    /// They stop with a `TypeError` in the next (`FnCx::lost_record_write`). Not in a program
    /// whose every conversion of a dynamic value makes a view.
    pub(crate) fn lost_record_writes(&mut self, lost: &mut Vec<Span>) -> bool {
        if self.object_impls.views.targets.is_empty() || self.program_constructs_proxies() {
            return false;
        }
        let before = lost.len();
        self.lost_held_writes(lost);
        let accepted = &self.object_impls.views.accepted;
        let mut known: FxHashSet<Span> = lost.iter().copied().collect();
        let all = self.find_record_casts();
        let mut found = all.written();
        // A field of the copy itself, where nothing looks at the record again.
        found.retain(|(c, at, field)| {
            !accepted.contains(&(c.from, c.to))
                && !known.contains(at)
                && !(field.is_none() && all.unseen(c))
        });
        for (c, at, field) in found {
            // What a field holds is the record's own where the record holds it as it is; from a
            // record of `any` it is converted, which gives the object itself where it is one.
            let shared = field.is_some_and(|t| match self.view_record(c.from) {
                Some(v) => self.dynamic(v).is_some() || self.record_holds(v, t, true),
                None => true,
            });
            if !shared && known.insert(at) {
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
            f: CONSTANTS,
            tested: FxHashMap::default(),
            locals: FxHashMap::default(),
            globals: FxHashMap::default(),
            captured: FxHashMap::default(),
            writes: vec![],
            calls: vec![],
            loops: vec![],
            given: FxHashMap::default(),
            arrows: FxHashMap::default(),
            shared: vec![],
            receivers: FxHashSet::default(),
            entries: vec![],
            names: FxHashMap::default(),
            returned: FxHashMap::default(),
            defines: false,
            held: false,
            wrote: FxHashSet::default(),
            dynamic: vec![],
            busy: FxHashSet::from_iter([CONSTANTS, FIELDS]),
            assigned: vec![],
            whole: FxHashSet::default(),
            bases: FxHashSet::default(),
            read_casts: FxHashSet::default(),
            parts: vec![],
            fields: FxHashSet::default(),
            by: Index::default(),
        };
        let own = |i: &usize| !std_def(self, DefId(*i as u32));
        for i in (0..self.defs.len()).filter(own) {
            let d = DefId(i as u32);
            let init = match (&self.defs[i], &self.info[i]) {
                (Some(Def::Global(g)), _) => Some(&g.init),
                (_, DefInfo::Global(g)) => g.init.as_ref(),
                (_, DefInfo::Adt(a)) => {
                    out.f = FIELDS;
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::expr(e, &mut out);
                    }
                    out.f = CONSTANTS;
                    None
                }
                _ => None,
            };
            let Some(init) = init else {
                continue;
            };
            out.globals.extend(out.cast(init).map(|c| (d, c)));
            if let E::Closure(c) = init.kind {
                out.arrows.insert(Var::Global(d), c);
            }
            if self.view_record(init.ty).is_some() {
                let given = (init.span, out.source(init));
                out.given.insert(Var::Global(d), given);
            }
            visit::expr(init, &mut out);
        }
        for i in (0..self.defs.len()).filter(own) {
            if let Some(Def::Fn(f)) = &self.defs[i] {
                out.f = DefId(i as u32);
                if f.is_generator {
                    out.busy.insert(out.f);
                }
                if let Some(e) = &f.body.block.value {
                    let of = out.returned_source(e);
                    out.returned.entry(out.f).or_default().push((of, e.span));
                }
                visit::block(&f.body.block, &mut out);
            }
        }
        out.index();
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
