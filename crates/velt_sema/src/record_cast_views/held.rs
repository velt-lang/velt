//! Records the program holds as `any` (`JSON.parse`'s among them) and casts to an object type
//! (#7056, #6606): which type's record it is shows only at run time, so every record type held as
//! `any` is a source of a view at each type the program writes to that such a value is cast to,
//! given as, or an element of an array is (`const y = a as { m: number }; y.m = 9`).
//!
//! What `JSON.parse` returns and nothing but the cast ever sees stays a copy
//! (`JSON.parse(s) as Config`, `const v: unknown = JSON.parse(s); return v as Config`): no one can
//! tell, and a copy is read faster.
//!
//! A type no view of a record works for (one with an array in a field, say) gets a copy too. A write
//! to a field of it stops with a `TypeError` where the program shows that it is lost: the value
//! cast is what a variable holds, or a part of it, and the variable is used again after the write
//! ([`Ctx::lost_held_writes`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::any_iface_sites::{held_types, std_def};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId,
};
use crate::object_copies::holders::Holders;
use crate::visit_ref::{self as visit, Visit};

/// What parses JSON: `JSON.parse`, and what sema calls for it where it knows the type.
const PARSE: [&str; 2] = ["JSON.parse", "jsonParseFromContext"];

/// What the program converts from an `any`, and where a value cast comes from.
struct Sites<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: DefId,
    /// The conversions, by the span of the value: the type, and the variable the value is.
    casts: Vec<(Span, TyId, Option<(DefId, LocalId)>)>,
    /// Those of what `JSON.parse` just returned.
    parsed: FxHashSet<Span>,
    /// The variables given that where they are declared, and how often each variable is named.
    holds: FxHashSet<(DefId, LocalId)>,
    named: FxHashMap<(DefId, LocalId), usize>,
    /// The variables that hold a record as an `any` (what `JSON.parse` returns too), with the
    /// variable of the record's own type; where each is declared, and where any is used.
    records: FxHashMap<(DefId, LocalId), Option<LocalId>>,
    declared: FxHashMap<(DefId, LocalId), Span>,
    used: FxHashMap<(DefId, LocalId), Vec<Span>>,
    captured: FxHashSet<(DefId, LocalId)>,
    /// The variables given another value, or into whose value the program puts one through `any`,
    /// which may be an object with a view of its own.
    changed: FxHashSet<(DefId, LocalId)>,
    loops: Vec<(DefId, Span)>,
    /// The casts of what such a variable holds, or of a part of it, by the span of the value; the
    /// variables the results are given to, and the writes to a field of one.
    of: FxHashMap<Span, ((DefId, LocalId), TyId)>,
    results: FxHashMap<(DefId, LocalId), Span>,
    writes: Vec<(Span, Span)>,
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

impl Sites<'_, '_> {
    /// Is `e` a call of `JSON.parse`?
    fn is_parse(&self, e: &Expr) -> bool {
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
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            let at = (self.f, *local);
            self.declared.insert(at, s.span);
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
        // A closure's capture of a variable is a use of it.
        if let E::Closure(c) = &e.kind {
            if let Some(Some(Def::Fn(f))) = self.cx.defs.get(c.0 as usize) {
                for k in &f.captures {
                    *self.named.entry((self.f, k.outer)).or_default() += 1;
                    self.captured.insert((self.f, k.outer));
                }
            }
        }
        match &e.kind {
            E::Local(l, _) => {
                self.used.entry((self.f, *l)).or_default().push(e.span);
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnySet),
                args,
            } => {
                let of = args.first().and_then(root).map(|l| (self.f, l));
                self.changed.extend(of);
            }
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = &place.kind {
                    self.changed.insert((self.f, *l));
                }
                if let E::Field { base, .. } = &place.kind {
                    let of = match &base.kind {
                        E::Local(l, _) => self.results.get(&(self.f, *l)).copied(),
                        _ => cast_at(base),
                    };
                    self.writes.extend(of.map(|c| (c, place.span)));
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
        let to = self.cx.ty.opt_payload(e.ty).unwrap_or(e.ty);
        self.casts.push((value.span, to, of));
        if let Some(l) = root(value) {
            self.of.insert(value.span, ((self.f, l), to));
        }
    }
}

impl Ctx<'_> {
    /// The pairs of a record type held as `any` and an object type such a value is converted to,
    /// where the program writes to one of the latter (module docs).
    pub(super) fn held_record_casts(&mut self) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        let mut to: Vec<TyId> = views.targets.clone();
        to.extend(views.members.iter().chain(&views.elements));
        to.extend(views.given.iter().map(|g| g.0));
        if to.is_empty() && !views.generic {
            return vec![];
        }
        let writes: Vec<_> = (views.writes.iter().filter(|w| !w.2))
            .map(|(at, name, _)| (*at, name.clone()))
            .chain(views.element_writes.iter().cloned())
            .collect();
        let records = match writes.is_empty() {
            true => vec![],
            false => self.held_records(),
        };
        if records.is_empty() {
            return vec![];
        }
        let sites = self.dynamic_casts();
        let unseen: FxHashSet<Span> = (sites.casts.iter())
            .filter(|(at, _, of)| {
                let alone = |v: &(DefId, LocalId)| {
                    sites.holds.contains(v) && sites.named.get(v) == Some(&2)
                };
                sites.parsed.contains(at) || of.as_ref().is_some_and(alone)
            })
            .map(|c| c.0)
            .collect();
        let kept: FxHashSet<TyId> = (sites.casts.iter())
            .filter(|c| !unseen.contains(&c.0))
            .map(|c| c.1)
            .collect();
        let views = &mut self.object_impls.views;
        views.casts.retain(|at| !unseen.contains(at));
        let elements: FxHashSet<TyId> = views.elements.iter().copied().collect();
        to.retain(|t| kept.contains(t) || elements.contains(t));
        to.extend(self.instantiated_view_targets());
        to.sort_unstable();
        to.dedup();
        let (mut out, mut told) = (vec![], Holders::default());
        for t in to {
            if self.declared_by_std(t) || !self.holds_written(t, &writes, &mut told) {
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

    /// Notes in `lost` the writes to a field of a copy of a record held as `any` that the program
    /// looks at again (module docs); whether there is a new one.
    pub(super) fn lost_held_writes(&mut self, lost: &mut Vec<Span>) -> bool {
        let accepted: FxHashSet<TyId> = (self.object_impls.views.accepted.iter())
            .filter(|p| self.view_record(p.0).is_some())
            .map(|p| p.1)
            .collect();
        let sites = self.dynamic_casts();
        let before = lost.len();
        for &(cast, at) in &sites.writes {
            let Some(&(held, to)) = sites.of.get(&cast) else {
                continue;
            };
            let Some(&record) = sites.records.get(&held) else {
                continue;
            };
            if sites.changed.contains(&held) {
                continue;
            }
            let seen = |v: (DefId, LocalId)| {
                let again = |u: &Span| u.file == at.file && u.lo >= at.hi;
                let inside = |l: &Span, x: &Span| l.file == x.file && l.lo <= x.lo && x.hi <= l.hi;
                let outside = |l: &Span| sites.declared.get(&v).is_none_or(|d| !inside(l, d));
                sites.captured.contains(&v)
                    || sites.used.get(&v).is_some_and(|u| u.iter().any(again))
                    || (sites.loops.iter()).any(|(f, l)| *f == v.0 && inside(l, &at) && outside(l))
            };
            let seen = seen(held) || record.is_some_and(|r| seen((held.0, r)));
            if seen && !accepted.contains(&to) && self.view_object(to) && !lost.contains(&at) {
                lost.push(at);
            }
        }
        lost.len() > before
    }

    /// The record types whose values the program holds as `any`, that of a parsed object included.
    fn held_records(&mut self) -> Vec<TyId> {
        let mut out: Vec<TyId> = held_types(self);
        out.retain(|&t| self.view_record(t).is_some());
        let parses = self.prelude_adt("JSON").is_some();
        if let (true, Some(d), Some(any)) = (parses, self.prelude_adt("Record"), self.any_type()) {
            let record = crate::hir::TyKind::Adt(d, vec![self.ty.str_, any]);
            out.push(self.ty.intern(record));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn dynamic_casts(&self) -> Sites<'_, '_> {
        let mut out = Sites {
            cx: self,
            f: super::CONSTANTS,
            casts: vec![],
            parsed: FxHashSet::default(),
            holds: FxHashSet::default(),
            named: FxHashMap::default(),
            records: FxHashMap::default(),
            declared: FxHashMap::default(),
            used: FxHashMap::default(),
            captured: FxHashSet::default(),
            changed: FxHashSet::default(),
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
