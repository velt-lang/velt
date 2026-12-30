//! Records the program holds as `any` (`JSON.parse`'s among them) and casts to an object type
//! (#7056, #6606): which type's record it is shows only at run time, so every record type held as
//! `any` is a source of a view at each type the program writes to, or compares with it, that such a
//! value is cast to,
//! given as, or an element of an array is (`const y = a as { m: number }; y.m = 9`).
//!
//! What `JSON.parse` returns and nothing but the cast ever sees stays a copy
//! (`JSON.parse(s) as Config`, `const v: unknown = JSON.parse(s); return v as Config`): no one can
//! tell, and a copy is read faster.
//!
//! A type no view of a record works for (one with an integer in a field, say) gets a copy too. A write
//! to a field of it stops with a `TypeError` where the program shows that it is lost: the value
//! cast is what a variable holds, or a part of it, and a use of the variable that may see the entry
//! written ([`super::looks`]) comes after the write ([`Ctx::lost_held_writes`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::apart::Apart;
use super::looks::{self, Keys, Look};
use crate::any_iface_sites::{held_types, std_def};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::object_copies::{holders::Holders, holds_by};
use crate::visit_ref::{self as visit, Visit};

/// What parses JSON: `JSON.parse`, and what sema calls for it where it knows the type.
const PARSE: [&str; 2] = ["JSON.parse", "jsonParseFromContext"];

/// A variable, by the function it is in.
pub(super) type Var = (DefId, LocalId);

/// What the program converts from an `any`, and where a value cast comes from.
pub(super) struct Sites<'a, 'm> {
    pub(super) cx: &'a Ctx<'m>,
    pub(super) f: DefId,
    /// The values nothing else gets to.
    pub(super) apart: Apart,
    /// The conversions, by the span of the value: the type, and the variable the value is.
    casts: Vec<(Span, TyId, Option<Var>)>,
    /// Those of what `JSON.parse` just returned.
    parsed: FxHashSet<Span>,
    /// The variables given that where they are declared, and how often each variable is named.
    holds: FxHashSet<Var>,
    named: FxHashMap<Var, usize>,
    /// The variables that hold a record as an `any` (what `JSON.parse` returns too), with the
    /// variable of the record's own type; where each is declared, and where any is used.
    records: FxHashMap<Var, Option<LocalId>>,
    declared: FxHashMap<Var, Span>,
    used: FxHashMap<Var, Vec<Look>>,
    /// What those uses do that do less than take the whole value, by the variable's span.
    looks: FxHashMap<Span, Look>,
    /// The variables closures capture, with what they are there.
    captured: FxHashMap<Var, Vec<Var>>,
    /// The variables given another value, or into whose value the program puts one through `any`,
    /// which may be an object with a view of its own.
    changed: FxHashSet<Var>,
    /// Where the program puts a value into an object through an `any` (`raw.name = "b"`), or takes one
    /// out, and the variable that holds the object, or one the object is within; `None`: another way to
    /// it (a module's constant, a field, a call), and any `delete`.
    sets: Vec<(Option<Var>, Span)>,
    /// Those whose object is what the variable holds, by the span of its use there.
    bases: FxHashSet<Span>,
    /// The variables declared with an object made there, by a literal or `JSON.parse`.
    fresh: FxHashSet<Var>,
    loops: Vec<(DefId, Span)>,
    /// The casts of what such a variable holds, or of a part of it, by the span of the value; the
    /// variables the results are given to, and the writes to a field of one.
    of: FxHashMap<Span, (Var, Keys, TyId)>,
    results: FxHashMap<Var, Span>,
    writes: Vec<FieldWrite>,
}

/// A write to a field of what a cast gives.
struct FieldWrite {
    /// The span of the value cast.
    cast: Span,
    at: Span,
    field: String,
    /// `y.n += 1`: it reads the field first.
    reads: bool,
}

/// The cast from an `any` that `e` is: the span of its value.
fn cast_at(e: &Expr) -> Option<Span> {
    match &e.kind {
        E::WrapSome(x) | E::UnwrapSome(x, _) => cast_at(x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } => args.first().map(|a| a.span),
        _ => None,
    }
}

/// The variable that `e` is, or is read a member of a member of.
fn root(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyGet | Intrinsic::AnyIndex),
            args,
        } => root(args.first()?),
        _ => super::variable(e),
    }
}

/// Does `e` make an object, seen as an `any`, that nothing else has?
fn makes_object(e: &Expr) -> bool {
    match &e.kind {
        E::ToDyn { expr, .. } | E::Upcast(expr) => makes_object(expr),
        E::New { .. } | E::AdtLit { .. } => true,
        _ => false,
    }
}

impl Sites<'_, '_> {
    /// The name of field `index` of object type `t`.
    fn field(&self, t: TyId, index: u32) -> Option<String> {
        match self.cx.ty.kind(self.cx.present(t)) {
            TyKind::Adt(d, _) => {
                let fields = &self.cx.adt(*d)?.fields;
                fields.get(index as usize).map(|f| f.name.clone())
            }
            _ => None,
        }
    }

    /// The loops around `at` that `v` is declared outside of.
    fn loops_around(&self, v: Var, at: Span) -> impl Iterator<Item = Span> + '_ {
        let inside = |l: Span, x: Span| l.file == x.file && l.lo <= x.lo && x.hi <= l.hi;
        let declared = self.declared.get(&v).copied();
        (self.loops.iter())
            .filter(move |(f, l)| {
                *f == v.0 && inside(*l, at) && declared.is_none_or(|d| !inside(*l, d))
            })
            .map(|(_, l)| *l)
    }

    /// May a use of `v` see the write `w` to the entry at `to` once it is over? `views` as in
    /// [`Look::sees`].
    fn seen(&self, v: Var, w: &FieldWrite, to: &Keys, views: &dyn Fn(TyId) -> bool) -> bool {
        let uses = self.used.get(&v).map_or(&[][..], Vec::as_slice);
        let sees = |u: &&Look| u.sees(self.cx, to, views);
        let after = |u: &Look| u.at.file == w.at.file && u.at.lo >= w.at.hi;
        if uses.iter().filter(sees).any(after) {
            return true;
        }
        // The next turn of a loop. The cast itself takes the same member there where its key is
        // known, and only a write that reads the field first tells.
        let again = |l: Span, u: &Look| {
            let own = w.cast.lo <= u.at.lo && u.at.hi <= w.cast.hi;
            let inside = l.file == u.at.file && l.lo <= u.at.lo && u.at.hi <= l.hi;
            inside && (!own || w.reads && to.iter().all(Option::is_some))
        };
        let mut loops = self.loops_around(v, w.at);
        if loops.any(|l| uses.iter().filter(sees).any(|u| again(l, u))) {
            return true;
        }
        // A closure may run at any time.
        let mut inner = self
            .captured
            .get(&v)
            .into_iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        while let Some(v) = inner.pop() {
            if self
                .used
                .get(&v)
                .is_some_and(|u| u.iter().any(|u| sees(&u)))
            {
                return true;
            }
            inner.extend(self.captured.get(&v).into_iter().flatten());
        }
        false
    }

    /// Is a value put into what `v` holds, through the `any`, after it was cast at `cast`?
    fn set_after(&self, v: Var, cast: Span) -> bool {
        let inside = |l: Span, x: Span| l.file == x.file && l.lo <= x.lo && x.hi <= l.hi;
        let after = |at: Span| {
            at.file != cast.file
                || at.lo >= cast.hi
                || self.loops_around(v, cast).any(|l| inside(l, at))
        };
        // (A closure may run at any time.)
        self.sets.iter().any(|s| s.0 == Some(v) && after(s.1)) || self.set_within(v)
    }

    /// May the program put a value into what is cast at `cast` after it, through an `any`? `of`: the
    /// variable that holds it, or what it is within. A value put into anything else counts, by
    /// whichever way the program came to it, but for an object only its own variable has; nothing does
    /// where nothing else gets to the value cast (`super::apart`).
    fn set_any(&self, of: Option<Var>, cast: Span) -> bool {
        let another = |s: &(Option<Var>, Span)| !s.0.is_some_and(|v| self.alone(v, s.1));
        if let Some(mut vars) = self.apart.vars(cast) {
            return vars.any(|v| self.set_after(v, cast));
        }
        let own = of.is_some_and(|v| self.set_after(v, cast));
        own || (self.sets.iter()).any(|s| (of.is_none() || s.0 != of) && another(s))
    }

    /// Has the write at `at` the object that `v` holds, which is made where that is declared and which
    /// nothing else gets?
    fn alone(&self, v: Var, at: Span) -> bool {
        let uses = self.used.get(&v).map_or(&[][..], Vec::as_slice);
        let its = |u: &Look| at.file == u.at.file && at.lo <= u.at.lo && u.at.hi <= at.hi;
        let given = |u: &Look| !self.bases.contains(&u.at) && u.takes();
        self.fresh.contains(&v)
            && !self.captured.contains_key(&v)
            && uses.iter().any(|u| its(u) && self.bases.contains(&u.at))
            && !uses.iter().any(given)
    }

    /// Does a closure put a value into what `v` holds?
    fn set_within(&self, v: Var) -> bool {
        (self.captured.get(&v).into_iter().flatten())
            .any(|&v| self.sets.iter().any(|s| s.0 == Some(v)) || self.set_within(v))
    }

    /// Is `v` given another value, or one put into its value, also in a closure?
    fn may_change(&self, v: Var) -> bool {
        self.changed.contains(&v)
            || (self.captured.get(&v).into_iter().flatten()).any(|&v| self.may_change(v))
    }

    /// Is `e` a call of `JSON.parse`?
    pub(super) fn is_parse(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Fn(f)) => {
                    let own = f.name.rsplit("::").next().unwrap_or_default();
                    PARSE.contains(&own) && std_def(self.cx, *d)
                }
                _ => false,
            },
            E::ToDyn { expr, .. } => self.is_parse(expr),
            _ => false,
        }
    }
}

impl Visit for Sites<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        self.group_stmt(s);
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            let at = (self.f, *local);
            self.declared.insert(at, s.span);
            if self.is_parse(init) || makes_object(init) {
                self.fresh.insert(at);
            }
            if self.is_parse(init) {
                self.holds.insert(at);
                self.records.insert(at, None);
            } else if let E::ToDyn { expr, .. } = &init.kind {
                if self.cx.view_record(expr.ty).is_some() {
                    self.records.insert(at, super::variable(expr));
                }
            }
            self.results.extend(cast_at(init).map(|c| (at, c)));
        }
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.loops.push((self.f, s.span));
        }
    }

    fn local(&mut self, l: LocalId) {
        *self.named.entry((self.f, l)).or_default() += 1;
    }

    fn expr(&mut self, e: &Expr) {
        self.group_expr(e);
        // A closure's capture of a variable is a use of it.
        if let E::Closure(c) = &e.kind {
            if let Some(Some(Def::Fn(f))) = self.cx.defs.get(c.0 as usize) {
                for k in &f.captures {
                    *self.named.entry((self.f, k.outer)).or_default() += 1;
                    let inner = self.captured.entry((self.f, k.outer)).or_default();
                    inner.push((*c, k.inner));
                }
            }
        }
        // The outermost comes first: all that is done with the member read.
        for look in looks::looks(self.cx, e) {
            self.looks.entry(look.at).or_insert(look);
        }
        match &e.kind {
            E::Local(l, _) => {
                let look = self.looks.get(&e.span).cloned();
                let look = look.unwrap_or_else(|| Look::whole(e.span));
                self.used.entry((self.f, *l)).or_default().push(look);
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnySet),
                args,
            } => {
                let of = args.first().and_then(root).map(|l| (self.f, l));
                self.changed.extend(of);
                self.sets.push((of, e.span));
                let held = args.first().filter(|x| super::variable(x).is_some());
                self.bases.extend(held.map(|x| x.span));
            }
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = &place.kind {
                    self.changed.insert((self.f, *l));
                }
                if let E::Field { base, index, .. } = &place.kind {
                    let of = match &base.kind {
                        E::Local(l, _) => self.results.get(&(self.f, *l)).copied(),
                        _ => cast_at(base),
                    };
                    let write = of.zip(self.field(base.ty, *index));
                    self.writes.extend(write.map(|(cast, field)| FieldWrite {
                        cast,
                        at: place.span,
                        field,
                        reads: matches!(e.kind, E::CompoundAssign { .. }),
                    }));
                }
            }
            _ => {}
        }
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &e.kind
        else {
            return;
        };
        let [value] = args.as_slice() else {
            return;
        };
        if self.is_parse(value) {
            self.parsed.insert(value.span);
        }
        let of = super::variable(value).map(|l| (self.f, l));
        let to = self.cx.present(e.ty);
        self.casts.push((value.span, to, of));
        if let Some((l, _, keys)) = looks::path(self.cx, value) {
            self.of.insert(value.span, ((self.f, l), keys, to));
        }
    }
}

/// The types of the casts of a value into which the program may put one after it, through an `any`
/// ([`Sites::set_any`]).
fn set_casts(sites: &Sites<'_, '_>) -> FxHashSet<TyId> {
    (sites.casts.iter())
        .filter(|(at, ..)| sites.set_any(sites.of.get(at).map(|of| of.0), *at))
        .map(|c| c.1)
        .collect()
}

/// The casts of a value nothing but the cast ever sees (module docs), and the types of the other
/// casts.
fn seen_casts(sites: &Sites<'_, '_>) -> (FxHashSet<Span>, FxHashSet<TyId>) {
    let unseen: FxHashSet<Span> = (sites.casts.iter())
        .filter(|(at, _, of)| {
            // In a loop it is cast again, with what was written before.
            let alone = |v: &Var| {
                sites.holds.contains(v)
                    && sites.named.get(v) == Some(&2)
                    && sites.loops_around(*v, *at).next().is_none()
            };
            sites.parsed.contains(at) || of.as_ref().is_some_and(alone)
        })
        .map(|c| c.0)
        .collect();
    let kept = (sites.casts.iter())
        .filter(|c| !unseen.contains(&c.0))
        .map(|c| c.1)
        .collect();
    (unseen, kept)
}

impl Ctx<'_> {
    /// The pairs of a record type held as `any` and an object type such a value is converted to,
    /// where the program writes to one of the latter, or compares one with a dynamic value (module
    /// docs).
    pub(super) fn held_record_casts(&mut self) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        let mut to: Vec<TyId> = views.targets.clone();
        to.extend(views.members.iter().chain(&views.elements));
        to.extend(views.given.iter().map(|g| g.0));
        if to.is_empty() && !views.generic {
            return vec![];
        }
        let writes = self.held_writes();
        let compared = self.object_impls.views.compared.clone();
        let records = match writes.is_empty() && compared.is_empty() {
            true => vec![],
            false => self.held_records(),
        };
        if records.is_empty() {
            return vec![];
        }
        let sites = self.dynamic_casts();
        let (unseen, kept) = seen_casts(&sites);
        let mut set = set_casts(&sites);
        // One in generic code (`x as T`) is of each type it is made for.
        if set.iter().any(|&t| self.has_type_params(t)) {
            set.extend(self.instantiated_view_targets());
        }
        let views = &mut self.object_impls.views;
        views.casts.retain(|at| !unseen.contains(at));
        let elements: FxHashSet<TyId> = views.elements.iter().copied().collect();
        to.retain(|t| kept.contains(t) || elements.contains(t));
        to.extend(self.instantiated_view_targets());
        to.sort_unstable();
        to.dedup();
        // Through the `any` only what is written after the cast tells: a copy has what was before.
        let direct: Vec<_> = (self.object_impls.views.writes.iter().filter(|w| !w.2))
            .map(|(at, name, _)| (*at, name.clone()))
            .chain(self.object_impls.views.element_writes.iter().cloned())
            .collect();
        let (mut out, mut told, mut told_any) = (vec![], Holders::default(), Holders::default());
        for t in to {
            let told = compared.contains(&t)
                || self.holds_written(t, &direct, &mut told)
                || set.contains(&t) && self.holds_written(t, &writes, &mut told_any);
            if self.declared_by_std(t) || !told {
                continue;
            }
            out.extend(records.iter().map(|&r| (r, t)));
            // Where one is given as `t` without a cast becomes a place of a view too.
            let given = self.object_impls.views.given.clone();
            let places = given.iter().filter(|g| g.0 == t).map(|g| g.1);
            let casts = &mut self.object_impls.views.casts;
            casts.extend(places.filter(|at| !unseen.contains(at)));
        }
        out
    }

    /// The writes that tell a copy of a record from it: to a field of an object type, to an element,
    /// and through an `any` to a key the program names (`raw.name = "b"`). One to a key known only at
    /// run time may be to anything, and would make a view of every such cast. One to an entry of a
    /// record (`r["name"] = "b"`) is the record's own, which a cast of the record itself looks at.
    fn held_writes(&self) -> Vec<(Option<TyId>, String)> {
        let views = &self.object_impls.views;
        (views.writes.iter())
            .filter(|w| !w.2 || !w.1.is_empty() && views.any_writes.contains(&w.1))
            .map(|(at, name, _)| (*at, name.clone()))
            .chain(views.element_writes.iter().cloned())
            .collect()
    }

    /// Notes in `lost` the writes to a field of a copy of a record held as `any` that the program
    /// looks at again (module docs); whether there is a new one.
    pub(super) fn lost_held_writes(&mut self, lost: &mut Vec<Span>) -> bool {
        let accepted: FxHashSet<TyId> = (self.object_impls.views.accepted.iter())
            .filter(|p| self.view_record(p.0).is_some())
            .map(|p| p.1)
            .collect();
        let sites = self.dynamic_casts();
        let before = lost.len();
        for w in &sites.writes {
            let Some((held, keys, to)) = sites.of.get(&w.cast) else {
                continue;
            };
            let Some(&record) = sites.records.get(held) else {
                continue;
            };
            if sites.may_change(*held) || accepted.contains(to) || lost.contains(&w.at) {
                continue;
            }
            let mut entry = keys.clone();
            entry.push(Some(w.field.clone()));
            let seen = |v: Var| sites.seen(v, w, &entry, &|t| accepted.contains(&t));
            let seen = seen(*held) || record.is_some_and(|r| seen((held.0, r)));
            if seen && self.view_object(*to) {
                lost.push(w.at);
            }
        }
        lost.len() > before
    }

    /// The record types whose values the program holds as `any`, that of a parsed object included.
    pub(crate) fn held_records(&mut self) -> Vec<TyId> {
        let mut out = self.own_held_records();
        // (`console.log` loads `JSON` in a program that parses nothing.)
        let parses = self.parses_records();
        if let (true, Some(d), Some(any)) = (parses, self.prelude_adt("Record"), self.any_type()) {
            let record = crate::hir::TyKind::Adt(d, vec![self.ty.str_, any]);
            out.push(self.ty.intern(record));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Does the program parse JSON to an `any`, whose objects are records of `any`?
    fn parses_records(&self) -> bool {
        self.object_impls.views.parsed && self.loads_adt("JSON")
    }

    /// The record types whose values the program itself makes an `any`, alone or within another
    /// value.
    fn own_held_records(&mut self) -> Vec<TyId> {
        let (mut out, mut seen) = (vec![], FxHashSet::default());
        let mut note = |cx: &mut Ctx, t: TyId| {
            if cx.view_record(t).is_some() {
                out.push(t);
            }
            false
        };
        for t in held_types(self) {
            holds_by(self, t, &mut note, &mut seen);
        }
        out
    }

    /// Does the program cast dynamic values to object types while it holds a record as one: a
    /// comparison may tell a copy from the record (`Views::compared`)?
    pub(crate) fn casts_records(&mut self) -> bool {
        self.object_impls.views.asked() && !self.held_records().is_empty()
    }

    /// Does the program cast what may be a record held as an `any` to an object type at which
    /// neither a view of one is made nor, without the member slots, a copy? Not where the program
    /// could tell a copy from the record: such a cast stops.
    pub(super) fn held_copies(&mut self) -> bool {
        if self.any.is_none_or(|a| a.members) {
            return false;
        }
        let mut to = self.object_impls.views.targets.clone();
        to.extend(self.instantiated_view_targets());
        let viewed = |cx: &Self, t: TyId| {
            let mut pairs = cx.object_impls.views.accepted.iter();
            pairs.any(|p| p.1 == t && cx.view_record(p.0).is_some())
        };
        to.retain(|&t| !self.declared_by_std(t) && !viewed(self, t));
        if to.is_empty() || !self.parses_records() && self.own_held_records().is_empty() {
            return false;
        }
        let compared = self.object_impls.views.compared.clone();
        let writes = self.held_writes();
        if writes.is_empty() && compared.is_empty() {
            return true;
        }
        let (kept, mut told) = (seen_casts(&self.dynamic_casts()).1, Holders::default());
        !(to.into_iter()).any(|t| {
            kept.contains(&t)
                && (compared.contains(&t) || self.holds_written(t, &writes, &mut told))
        })
    }

    fn dynamic_casts(&self) -> Sites<'_, '_> {
        // (A `delete` is a call of std's, by one of several functions.)
        let mut deleted = self.object_impls.views.deleted.iter();
        let deletes = deleted.any(|(t, _)| t.is_none());
        let mut out = Sites {
            cx: self,
            f: super::CONSTANTS,
            apart: Apart::default(),
            casts: vec![],
            parsed: FxHashSet::default(),
            holds: FxHashSet::default(),
            named: FxHashMap::default(),
            records: FxHashMap::default(),
            declared: FxHashMap::default(),
            used: FxHashMap::default(),
            looks: FxHashMap::default(),
            captured: FxHashMap::default(),
            changed: FxHashSet::default(),
            sets: deletes.then_some((None, Span::DUMMY)).into_iter().collect(),
            bases: FxHashSet::default(),
            fresh: FxHashSet::default(),
            loops: vec![],
            of: FxHashMap::default(),
            results: FxHashMap::default(),
            writes: vec![],
        };
        for i in (0..self.defs.len()).filter(|&i| !std_def(self, DefId(i as u32))) {
            match (&self.defs[i], &self.info[i]) {
                (Some(Def::Fn(f)), _) => {
                    out.f = DefId(i as u32);
                    visit::block(&f.body.block, &mut out);
                    out.f = super::CONSTANTS;
                }
                (Some(Def::Global(g)), _) => visit::expr(&g.init, &mut out),
                (_, DefInfo::Global(g)) => {
                    if let Some(e) = &g.init {
                        visit::expr(e, &mut out);
                    }
                }
                _ => {}
            }
        }
        out
    }
}
