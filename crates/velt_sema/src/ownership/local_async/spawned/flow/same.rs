//! The assignments that may give a field the value it has, so that nothing is changed by them:
//! `c.n = c.n`, and `c.id = 1` where that is what `id` starts with or was set to before.
//!
//! A literal is taken for another value when it is none of: what the field starts with, what the body
//! assigns to such a field elsewhere, and what the object is made of here.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Def, Expr, ExprKind as E, Lit, LocalId, TyKind, UnOp};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::{unshared, Whose};
use super::place;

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
        E::Lit(Lit::Int(n)) => Some(format!("{}", *n as f64)),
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

/// The literals field `e` of an object may start with: its initializer's, and those its class's
/// constructor assigns.
fn starts(cx: &Ctx, e: &Expr) -> Vec<String> {
    let E::Field { base, index, .. } = &unshared(e).kind else {
        return vec![];
    };
    let mut ty = base.ty;
    while let TyKind::Option(t, _) = cx.ty.kind(ty) {
        ty = *t;
    }
    let TyKind::Adt(d, _) = cx.ty.kind(ty) else {
        return vec![];
    };
    let Some(a) = cx.adt(*d) else { return vec![] };
    let init = a
        .fields
        .get(*index as usize)
        .and_then(|f| f.default.as_ref());
    let mut out: Vec<String> = init.and_then(literal).into_iter().collect();
    if let Some(Some(Def::Fn(f))) = a.ctor.map(|c| &cx.defs[c.0 as usize]) {
        struct Sets(u32, Vec<String>);
        impl Visit for Sets {
            fn expr(&mut self, e: &Expr) {
                if let E::Assign { place, value } = &e.kind {
                    if matches!(&place.kind, E::Field { index, .. } if *index == self.0) {
                        self.1.extend(literal(value));
                    }
                }
            }
        }
        let mut sets = Sets(*index, vec![]);
        walk::block(&f.body.block, &mut sets);
        out.extend(sets.1);
    }
    out
}
