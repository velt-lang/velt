//! The writes of a view that always stop, said at build time: `c.x = "a"` of a `c` given by a cast of
//! an object whose `x` is a `number`. Which object a variable holds is told only where it is given
//! by the cast itself, and never assigned again: any other write may be of an object that takes it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use super::{Known, Uses, Write};
use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic, LocalDef, LocalId};
use crate::hir::{Stmt, StmtKind, TyId, TyKind};
use crate::visit_ref::{self as visit, Visit};

/// The objects the variables of a body hold: the type each had before it was cast.
pub(super) type Objects = FxHashMap<LocalId, TyId>;

/// Calls `f` on every expression of `b`, a body with the variables `locals`, with the objects of the
/// variables made so far.
pub(super) fn exprs(b: &Block, locals: &[LocalDef], f: &mut dyn FnMut(&Expr, &Objects)) {
    struct Exprs<'a> {
        body: &'a Block,
        locals: &'a [LocalDef],
        /// The variables assigned after they are made, once asked.
        assigned: Option<FxHashSet<LocalId>>,
        objects: Objects,
        f: &'a mut dyn FnMut(&Expr, &Objects),
    }
    impl Visit for Exprs<'_> {
        fn stmt(&mut self, s: &Stmt) {
            let StmtKind::Let {
                local,
                init: Some(e),
            } = &s.kind
            else {
                return;
            };
            let Some(t) = object_of(e, &self.objects) else {
                return;
            };
            let assigned = (self.assigned).get_or_insert_with(|| assigned(self.body));
            // One a closure assigns lives in a cell.
            let boxed = (self.locals.get(local.0 as usize)).is_none_or(|l| l.boxed);
            if !boxed && !assigned.contains(local) {
                self.objects.insert(*local, t);
            }
        }
        fn expr(&mut self, e: &Expr) {
            (self.f)(e, &self.objects);
        }
    }
    let mut v = Exprs {
        body: b,
        locals,
        assigned: None,
        objects: Objects::default(),
        f,
    };
    visit::block(b, &mut v);
}

/// The variables `b` assigns.
fn assigned(b: &Block) -> FxHashSet<LocalId> {
    let mut out = FxHashSet::default();
    visit::exprs(b, &mut |e| {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Local(l, _) = &place.kind {
                out.insert(*l);
            }
        }
    });
    out
}

/// The type of the object `e` is, a cast (`o as unknown as Q`) or a variable given by one.
fn object_of(e: &Expr, objects: &Objects) -> Option<TyId> {
    match &e.kind {
        E::ToDyn { expr, .. } => object_of(expr, objects).or(Some(expr.ty)),
        E::Local(l, _) => objects.get(l).copied(),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share),
            args,
        } => object_of(args.first()?, objects),
        _ => None,
    }
}

impl Ctx<'_> {
    /// Notes the writes of `uses` that always stop, of an object of type `from` seen at `to`, a view.
    pub(super) fn note_stops(&mut self, (from, to): (TyId, TyId), uses: &Uses, known: &mut Known) {
        for w in uses.writes.iter().filter(|w| w.object.is_some()) {
            let is = |cx: &mut Self, t: Option<TyId>, of: TyId| {
                t.is_some_and(|t| {
                    let t = cx.view_core(t);
                    t == of || cx.one_type(t, of)
                })
            };
            let Some(at) = w
                .span
                .filter(|_| is(self, w.object, from) && is(self, w.at, to))
            else {
                continue;
            };
            let fields = known.fields_of(self, from).unwrap_or_default();
            let Some(&(_, have, optional)) = fields.iter().find(|f| f.0 == w.name) else {
                continue;
            };
            if let Some(d) = self.write_stops(w, (from, have, optional), at) {
                known.warn(at, d);
            }
        }
    }

    /// What is said of the write `w` at `at` to a field of type `have` of an object of type `from`,
    /// if it always stops.
    fn write_stops(
        &mut self,
        w: &Write,
        (from, have, optional): (TyId, TyId, bool),
        at: Span,
    ) -> Option<Diagnostic> {
        let (name, own) = (&w.name, self.display(from));
        let class = self.view_class(from);
        if w.delete {
            if optional && !class {
                return None;
            }
            let (msg, note) = match class {
                true => (
                    format!("this `delete` stops with a `TypeError`: the object is an instance of `{own}`, which always has `{name}`"),
                    "set the field to `undefined`, or hold it in an object type".to_string(),
                ),
                false => (
                    format!("this `delete` stops with a `TypeError`: the object it is made of always has `{name}`"),
                    format!("the object is a `{own}`: declare the field optional there (`{name}?: ...`), or make a new object without it"),
                ),
            };
            return Some(Diagnostic::warning(msg, at).with_note(note));
        }
        if self.readonly_field(from, name) {
            let msg = format!(
                "this write stops with a `TypeError`: `{own}` declares `{name}` `readonly`"
            );
            let note = "declare the field without `readonly`, or make a new object";
            return Some(Diagnostic::warning(msg, at).with_note(note));
        }
        let value = w.value.filter(|&v| self.never_held(have, v))?;
        let (value, have) = (self.display(value), self.display(have));
        let msg = format!(
            "this write stops with a `TypeError`: the object declares `{name}` as `{have}`, which holds no `{value}`"
        );
        let note = format!(
            "the object is a `{own}`: declare the field wider there, or make a new object (`{{ ...o, {name}: ... }}`)"
        );
        Some(Diagnostic::warning(msg, at).with_note(note))
    }

    /// Is no value of type `value` one that a field of type `have` holds, both of primitives alone?
    fn never_held(&mut self, have: TyId, value: TyId) -> bool {
        if !(self.only_primitives(have) && self.only_primitives(value)) {
            return false;
        }
        let shares = |a: crate::hir::Nothing, b: crate::hir::Nothing| {
            a.has_null() && b.has_null() || a.has_undefined() && b.has_undefined()
        };
        let nothings = self.ty.nothing_of(have).zip(self.ty.nothing_of(value));
        if nothings.is_some_and(|(a, b)| shares(a, b)) {
            return false;
        }
        let members = |cx: &mut Self, t: TyId| {
            let core = cx.view_core(t);
            cx.union_members(core).unwrap_or_else(|| vec![core])
        };
        let (of, to) = (members(self, value), members(self, have));
        let mut pairs = of.iter().flat_map(|&v| to.iter().map(move |&h| (h, v)));
        !pairs.any(|(h, v)| {
            !matches!(self.ty.kind(v), TyKind::Never)
                && (self.one_type(h, v)
                    || self.holds_literals_of(h, v)
                    || self.holds_literals_of(v, h))
        })
    }
}

/// `warnings` each once: a write of a body may be of more than one pair.
pub(super) fn once(warnings: Vec<(Span, Diagnostic)>) -> Vec<Diagnostic> {
    let mut seen = FxHashSet::default();
    (warnings.into_iter())
        .filter(|(at, _)| seen.insert((at.file.0, at.lo, at.hi)))
        .map(|(_, d)| d)
        .collect()
}
