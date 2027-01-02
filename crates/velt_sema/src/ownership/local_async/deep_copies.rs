//! Values that nothing captured is a part of, for [`super::reach`]: a deep copy (`d.clone()`,
//! `structuredClone(d)`), what a function that returns nothing else gives (`const copy = (d: Data) =>
//! d.clone()`), and an array of such (`rows.map((r) => r.clone())`). Other copies are of the value
//! itself, and share what it holds (`rows.slice()[0]` is `rows[0]`).
//!
//! That holds until something of the captured object is put into the copy, which a body can do by many ways
//! (`c.rows = d.rows`, by another name of `c`, in a function or a closure given both). So the copies of a body count
//! as such only where it can do so by none ([`apart`]); in any other they are what every new value given the object is,
//! one that may hold it.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, TyId, TyKind,
};
use crate::ownership::local_closures::walk;
use crate::type_reach::Look;
use crate::visit_ref;

use super::changes::{in_library, unconverted, Memo, Roots};
use super::fn_names::callee_name;
use super::reach::{binds, plain, reached_locals, reaches, stores, Values};
use super::types::fn_like;

/// How many functions down a returned copy is looked for.
const MAX_CALLS: u8 = 4;

/// How many levels of a type are searched for a class that copies itself.
const MAX_LEVELS: u32 = 12;

/// Is `e` such a value? `false` where it isn't known.
pub(super) fn deep_copy(cx: &mut Ctx, e: &Expr) -> bool {
    copied(cx, e, MAX_CALLS)
}

fn copied(cx: &mut Ctx, e: &Expr, calls: u8) -> bool {
    let e = match &e.kind {
        E::Await(x) => unconverted(x),
        _ => unconverted(e),
    };
    let E::Call { callee, args } = &e.kind else {
        return false;
    };
    match callee {
        Callee::Intrinsic(Intrinsic::Clone) => !copies_itself(cx, e.ty),
        Callee::Def(d, _) if in_library(cx, *d) => {
            let name = callee_name(cx, *d).map(|(n, _)| n).unwrap_or_default();
            match (name.as_str(), args.get(1).map(|a| &unconverted(a).kind)) {
                ("structuredClone", _) => true,
                ("map", Some(E::Closure(k))) => returns_copies(cx, *k, calls),
                _ => false,
            }
        }
        Callee::Def(d, _) => returns_copies(cx, *d, calls),
        _ => false,
    }
}

/// Is each value `d` returns one?
fn returns_copies(cx: &mut Ctx, d: DefId, calls: u8) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    if calls == 0 {
        return false;
    }
    let values = Values::of(f).0;
    !values.is_empty() && values.iter().all(|x| copied(cx, x, calls - 1))
}

/// May a copy of a `t` run a `clone()` of the program's, which may give away what it likes
/// ([`Ctx::own_clone`])?
fn copies_itself(cx: &mut Ctx, t: TyId) -> bool {
    let mut look = |cx: &mut Ctx, t: TyId| match cx.ty.kind(t).clone() {
        TyKind::Param(_) => Look::Found,
        TyKind::Shared(_) | TyKind::Dyn(..) | TyKind::FnPtr { .. } => Look::Stop,
        TyKind::Adt(d, _) if cx.own_clone(d).is_some_and(|m| !in_library(cx, m)) => Look::Found,
        k => Look::Parts(cx.parts_of(k)),
    };
    cx.find_within(t, MAX_LEVELS, &mut look).is_some()
}

/// Does `f` put nothing that its `roots` reach where a deep copy it makes could hold it? It does where it stores
/// such a value anywhere (`x.f = d.rows`, `xs.push(d)`), and where a call, a new value or a closure has one beside
/// something of a copy. `false` too for a body without such copies.
pub(super) fn apart(cx: &mut Ctx, f: &FnDef, roots: &Roots, memo: &mut Memo) -> bool {
    let mut all: Vec<Expr> = vec![];
    let mut makes = false;
    visit_ref::exprs(&f.body.block, &mut |e| {
        makes = makes || deep_copy(cx, e);
    });
    if !makes {
        return false;
    }
    visit_ref::exprs(&f.body.block, &mut |e| {
        let puts = matches!(
            e.kind,
            E::Assign { .. }
                | E::Call { .. }
                | E::New { .. }
                | E::AdtLit { .. }
                | E::Variant { .. }
                | E::ArrayLit(_)
                | E::Tuple(_)
                | E::Closure(_)
        );
        if puts {
            all.push(e.clone());
        }
    });
    let mut of = Sides {
        copies: copies_of(cx, f),
        reached: Roots::default(),
        by_closure: (false, false),
    };
    let around = std::mem::replace(&mut memo.apart, true);
    of.reached = reached_locals(cx, f, roots, memo);
    for e in &all {
        if let E::Closure(k) = e.kind {
            let (copy, reached) = of.captured(cx, k);
            of.by_closure.0 |= copy;
            of.by_closure.1 |= reached;
        }
    }
    let apart = !all.iter().any(|e| of.meet(cx, e, memo));
    memo.apart = around;
    apart
}

/// The locals of `f` that are bound to something of a deep copy, or to what one is stored in.
fn copies_of(cx: &mut Ctx, f: &FnDef) -> FxHashSet<LocalId> {
    let (binds, mut found) = (binds(cx, f, false), FxHashSet::default());
    loop {
        let before = found.len();
        for (locals, from, _) in &binds {
            if has_copy(cx, from, &found) {
                found.extend(locals.iter().copied());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// Does `e` name one of `copies`, make one or capture one?
fn has_copy(cx: &mut Ctx, e: &Expr, copies: &FxHashSet<LocalId>) -> bool {
    let mut found = false;
    visit_ref::exprs_in(e, &mut |x| {
        found = found
            || match &x.kind {
                E::Local(l, _) => copies.contains(l),
                E::Closure(k) => captures(cx, *k).iter().any(|l| copies.contains(l)),
                _ => deep_copy(cx, x),
            };
    });
    found
}

fn captures(cx: &Ctx, k: DefId) -> Vec<LocalId> {
    match &cx.defs[k.0 as usize] {
        Some(Def::Fn(f)) => f.captures.iter().map(|c| c.outer).collect(),
        _ => vec![],
    }
}

/// What a body has of deep copies, and of the roots.
struct Sides {
    copies: FxHashSet<LocalId>,
    reached: Roots,
    /// Does a closure of the body capture one of these, one of those? Any function value may be it.
    by_closure: (bool, bool),
}

impl Sides {
    /// Does closure `k` capture something of a copy, something reached?
    fn captured(&self, cx: &Ctx, k: DefId) -> (bool, bool) {
        let all = captures(cx, k);
        (
            all.iter().any(|l| self.copies.contains(l)),
            all.iter().any(|l| self.reached.contains_key(l)),
        )
    }

    /// Is `e` something of a copy, something reached?
    fn of(&self, cx: &mut Ctx, e: &Expr, memo: &mut Memo) -> (bool, bool) {
        if plain(cx, e.ty) {
            return (false, false);
        }
        let (mut copy, mut reached) = (has_copy(cx, e, &self.copies), false);
        reached |= reaches(cx, e, &self.reached, memo).is_some();
        match unconverted(e).kind {
            E::Closure(k) => reached |= self.captured(cx, k).1,
            _ if fn_like(cx, e.ty) => {
                copy |= self.by_closure.0;
                reached |= self.by_closure.1;
            }
            _ => {}
        }
        (copy, reached)
    }

    /// May `e` put something reached into a copy, or where one may be?
    fn meet(&self, cx: &mut Ctx, e: &Expr, memo: &mut Memo) -> bool {
        match &e.kind {
            E::Closure(k) => self.captured(cx, *k) == (true, true),
            E::Assign { place, value } => {
                !matches!(place.kind, E::Local(..)) && self.of(cx, value, memo).1
            }
            kind => {
                let mut parts = vec![];
                walk::children(e, &mut |x| parts.push(x.clone()));
                let sides: Vec<_> = parts.iter().map(|x| self.of(cx, x, memo)).collect();
                let stored = matches!(kind, E::Call { callee, .. } if stores(cx, callee))
                    && sides.iter().skip(1).any(|s| s.1);
                let beside = (sides.iter().enumerate())
                    .any(|(i, a)| a.0 && (sides.iter().enumerate()).any(|(j, b)| i != j && b.1));
                stored || beside
            }
        }
    }
}
