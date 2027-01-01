//! The assignments that may give a field the value it has, so that nothing is changed by them:
//! `c.n = c.n`, and `c.id = 1` where that is what `id` starts with or was set to before.
//!
//! A literal is taken for another value when it is none of: what the field starts with, what the body
//! assigns to such a field elsewhere, and what the object is made of here.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Def, DefId, Expr, ExprKind as E, Lit, LocalId, Pat, PatKind, TyKind, UnOp,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::{unshared, Whose};
use super::place;

/// Does `pat` take the fields of an object by their names?
pub(super) fn by_name(pat: &Pat) -> bool {
    matches!(pat.kind, PatKind::Adt { .. })
}

/// A literal assigned to a field.
struct Set {
    of: Whose,
    /// The last field on the way, and what the field starts with, if that is known.
    field: String,
    starts: Vec<String>,
    value: String,
    at: Span,
}

#[derive(Default)]
pub(super) struct Literals {
    sets: Vec<Set>,
    /// Those that give a field its own value.
    own: FxHashSet<Span>,
    /// The locals given a new object, with the literals it is made of.
    made: FxHashMap<LocalId, Vec<String>>,
}

/// The literal `e` is, as text.
fn literal(e: &Expr) -> Option<String> {
    match &unshared(e).kind {
        E::Lit(Lit::Int(n)) => Some(format!("{}", n.get() as f64)),
        E::Lit(Lit::Float(x)) => Some(format!("{x}")),
        E::Lit(l) => Some(format!("{l:?}")),
        E::Unary {
            op: UnOp::Neg,
            expr: x,
        } => Some(format!("-{}", literal(x)?)),
        _ => None,
    }
}

/// The literals in `e`.
fn literals(e: &Expr) -> Vec<String> {
    struct In(Vec<String>);
    impl Visit for In {
        fn expr(&mut self, e: &Expr) {
            self.0.extend(literal(e));
        }
    }
    let mut found = In(vec![]);
    walk::expr(e, &mut found);
    found.0
}

impl Literals {
    /// Local `l` is declared as `e`.
    pub fn made(&mut self, l: LocalId, e: &Expr) {
        if matches!(unshared(e).kind, E::New { .. } | E::AdtLit { .. }) {
            self.made.insert(l, literals(e));
        }
    }

    /// `value` is assigned to `to`, the fields of a value it is, at `at`.
    pub fn assigned(
        &mut self,
        cx: &Ctx,
        (of, fields, to): (Whose, Vec<String>, &Expr),
        value: &Expr,
        at: Span,
    ) {
        if place(cx, value).is_some_and(|(v, f)| v == of && f == fields) {
            self.own.insert(at);
        }
        let (Some(value), Some(field)) = (literal(value), fields.last()) else {
            return;
        };
        self.sets.push(Set {
            of,
            field: field.clone(),
            starts: starts(cx, to),
            value,
            at,
        });
    }

    /// The assignments that may give a field the value it has.
    pub fn same(&self) -> FxHashSet<Span> {
        let may = |s: &&Set| {
            let made = match s.of {
                Whose::Local(l) => self.made.get(&l),
                Whose::Global(_) => None,
            };
            let again = |x: &Set| x.at != s.at && x.field == s.field && x.value == s.value;
            s.starts.contains(&s.value)
                || self.sets.iter().any(again)
                || made.is_some_and(|m| m.contains(&s.value))
        };
        let sets = self.sets.iter().filter(may).map(|s| s.at);
        sets.chain(self.own.iter().copied()).collect()
    }
}

/// The class or object type that field `e` is of, and the field's index there.
fn field_of(cx: &Ctx, e: &Expr) -> Option<(DefId, u32)> {
    let E::Field { base, index, .. } = &unshared(e).kind else {
        return None;
    };
    let mut ty = base.ty;
    while let TyKind::Option(t, _) = cx.ty.kind(ty) {
        ty = *t;
    }
    match cx.ty.kind(ty) {
        TyKind::Adt(d, _) => Some((*d, *index)),
        _ => None,
    }
}

/// The literals field `e` of an object may start with: its initializer's, and those its class's
/// constructor assigns.
fn starts(cx: &Ctx, e: &Expr) -> Vec<String> {
    let Some((d, index)) = field_of(cx, e) else {
        return vec![];
    };
    let Some(a) = cx.adt(d) else { return vec![] };
    let init = (a.fields.get(index as usize)).and_then(|f| f.default.as_ref());
    let mut out: Vec<String> = init.and_then(literal).into_iter().collect();
    if let Some(Some(Def::Fn(f))) = a.ctor.map(|c| &cx.defs[c.0 as usize]) {
        out.extend(set_in(&f.body.block, index));
    }
    out
}

/// The literals `b` assigns to the fields with index `index` of what it has.
fn set_in(b: &Block, index: u32) -> Vec<String> {
    let mut out = vec![];
    each_set(b, &mut |place, value, _| {
        if matches!(&place.kind, E::Field { index: i, .. } if *i == index) {
            out.push(value);
        }
    });
    out
}

/// Each literal `b` assigns to a field: the field, the literal and where that is.
fn each_set(b: &Block, f: &mut dyn FnMut(&Expr, String, Span)) {
    struct Sets<'a>(&'a mut dyn FnMut(&Expr, String, Span));
    impl Visit for Sets<'_> {
        fn expr(&mut self, e: &Expr) {
            let E::Assign { place, value } = &e.kind else {
                return;
            };
            if let (E::Field { .. }, Some(v)) = (&unshared(place).kind, literal(value)) {
                (self.0)(place, v, e.span);
            }
        }
    }
    walk::block(b, &mut Sets(f));
}

/// The constructor of the class field `e` is of.
fn ctor_of(cx: &Ctx, e: &Expr) -> Option<DefId> {
    cx.adt(field_of(cx, e)?.0)?.ctor
}

/// Of each literal `b`, the body of `d`, assigns to a field, in order: may it be the value the field
/// has? (What a constructor gives its own class's fields is what they start with.)
pub(in super::super) fn own_values(cx: &Ctx, d: DefId, b: &Block) -> Vec<bool> {
    let mut at = vec![];
    each_set(b, &mut |place, _, span| {
        if ctor_of(cx, place) != Some(d) {
            at.push(span);
        }
    });
    if at.is_empty() {
        return vec![];
    }
    let same = super::Flow::new(cx, b).same;
    at.iter().map(|s| same.contains(s)).collect()
}

/// Does `b` assign a literal to a field of the class with constructor `ctor`?
pub(in super::super) fn sets_field_of(cx: &Ctx, ctor: DefId, b: &Block) -> bool {
    let mut any = false;
    each_set(b, &mut |place, _, _| {
        any |= ctor_of(cx, place) == Some(ctor)
    });
    any
}

/// The constructor `ctor` was `was` and is `now`: is a literal that one of `bodies` assigns to a
/// field of its class the value the field starts with in one of the two alone?
pub(in super::super) fn starts_differ<'b>(
    cx: &Ctx,
    ctor: DefId,
    (was, now): (&Block, &Block),
    bodies: impl Iterator<Item = &'b Block>,
) -> bool {
    let mut differ = false;
    for b in bodies {
        each_set(b, &mut |place, value, _| {
            if let (Some((_, i)), true) = (field_of(cx, place), ctor_of(cx, place) == Some(ctor)) {
                differ |= set_in(was, i).contains(&value) != set_in(now, i).contains(&value);
            }
        });
        if differ {
            return true;
        }
    }
    false
}
