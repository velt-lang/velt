//! A record cast to an object type through `unknown` or `any` (`r as unknown as { p: number }`,
//! #6114) is a view of the record, as an object cast to another layout is one of the object
//! (`crate::view_refusal`): its fields are the record's entries, read and written there. A pair
//! of a record and an object type is one a view works for where each value the type's fields may
//! hold is one the record holds as it is: of a member of its value type, or a primitive for a
//! record of `any` or `unknown`. Any other would be converted at each read.
//!
//! An optional field is an entry that may be missing. A cast whose result is only read once, by a
//! destructuring or a member read (`(r as unknown as X).p`), can't be told from a copy and stays
//! one ([`Ctx::record_casts`]). So does one no view works for; a write to a field of its result,
//! which the record would not see, is an error ([`Ctx::report_record_copies`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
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
    /// The variables that hold one: a function's, a module's.
    locals: FxHashMap<(DefId, LocalId), Cast>,
    globals: FxHashMap<DefId, Cast>,
    /// The variable each captured one of a closure is, in the function that makes the closure.
    captured: FxHashMap<(DefId, LocalId), (DefId, LocalId)>,
    writes: Vec<Write>,
}

/// A write to field `index` of what a cast gave.
struct Write {
    to: Holder,
    index: u32,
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

    /// The writes to the result of a cast, with the field's name.
    fn written(&self) -> Vec<(Cast, String, Span)> {
        let mut out = vec![];
        for w in &self.writes {
            let cast = match &w.to {
                Holder::Cast(c) => Some(*c),
                Holder::Global(d) => self.globals.get(d).copied(),
                Holder::Local(f, l) => {
                    let (mut at, mut hops) = ((*f, *l), 0);
                    while let (Some(&up), true) = (self.captured.get(&at), hops < 64) {
                        (at, hops) = (up, hops + 1);
                    }
                    self.locals.get(&at).copied()
                }
            };
            let Some(cast) = cast else {
                continue;
            };
            if let TyKind::Adt(d, _) = self.cx.ty.kind(cast.to) {
                let field = self.cx.adt(*d).and_then(|a| a.fields.get(w.index as usize));
                out.extend(field.map(|f| (cast, f.name.clone(), w.at)));
            }
        }
        out
    }
}

/// The type of the value `e` makes dynamic: of the record where one or nothing is (`r as unknown`
/// of an `r: R | null` tests it).
fn made_dynamic(e: &Expr) -> Option<TyId> {
    match &e.kind {
        E::ToDyn { expr, .. } => Some(expr.ty),
        E::If { then, els, .. } => made_dynamic(els).or_else(|| made_dynamic(then)),
        E::Match { arms, .. } => arms.iter().rev().find_map(|a| made_dynamic(&a.body)),
        E::Block(b) => made_dynamic(b.value.as_ref()?),
        _ => None,
    }
}

impl Visit for Casts<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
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
                    self.locals.insert((self.f, *local), c);
                }
                None => {}
            },
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Field { base, .. } => self.once.extend(self.cast(base).map(|c| c.at)),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Field { base, index, .. } = &place.kind {
                    let write = |to| Write {
                        to,
                        index: *index,
                        at: e.span,
                    };
                    self.writes.extend(self.holder(base).map(write));
                }
            }
            E::Closure(c) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                    let outer = |k: &crate::hir::Capture| ((*c, k.inner), (self.f, k.outer));
                    self.captured.extend(f.captures.iter().map(outer));
                }
            }
            _ => self.all.extend(self.cast(e)),
        }
    }
}

impl Ctx<'_> {
    /// The value type of the record with string keys `t` is.
    pub(crate) fn view_record(&self, t: TyId) -> Option<TyId> {
        let (k, v) = self.record_type_args(t)?;
        (k == self.ty.str_ && !self.has_type_params(v)).then_some(v)
    }

    /// The pairs of a record and the object type the program casts it to, where the result is kept
    /// or written to (module docs).
    pub(crate) fn record_casts(&self) -> Vec<(TyId, TyId)> {
        let found = self.find_record_casts();
        let written = found.written();
        let mut out = vec![];
        for c in &found.all {
            let kept = !found.once.contains(&c.at) || written.iter().any(|w| w.0.at == c.at);
            if kept && !out.contains(&(c.from, c.to)) {
                out.push((c.from, c.to));
            }
        }
        out
    }

    /// Report the writes to a copy of a record a cast made, where no view works for it. Not in a
    /// program whose every conversion of a dynamic value makes a view.
    pub(crate) fn report_record_copies(&mut self) {
        if self.object_impls.views.targets.is_empty() || self.program_constructs_proxies() {
            return;
        }
        let accepted = self.object_impls.views.accepted.clone();
        for (c, name, at) in self.find_record_casts().written() {
            if accepted.contains(&(c.from, c.to)) {
                continue;
            }
            let (from, to) = (self.display(c.from), self.display(c.to));
            let d = Diagnostic::error(
                format!("`{name}` is assigned on a copy of the `{from}`, which would not see it"),
                at,
            );
            self.error(d.with_label(c.at, format!("cast to `{to}` here, which copies its entries")).with_note(
                "a record is seen as an object type where each of the type's fields holds only values the record can, and the program neither spreads such an object nor freezes one: assign the record's own entry instead",
            ));
        }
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
