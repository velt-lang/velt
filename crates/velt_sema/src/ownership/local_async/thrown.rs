//! What the variable of a `catch` holds of a body's other variables, for [`super::reach`]: of
//! `try { throw new Failed(cfg); } catch (e) { … }`, that `e` holds `cfg`, also when a function of
//! the program that is given it throws it.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, LocalId, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::in_library;
use super::reach::{constructor, Bind};

/// Functions deeper than this in the calls of a `try` are not asked what they throw.
const MAX_DEPTH: u8 = 4;

/// What a body throws, and the functions it calls.
#[derive(Default)]
struct Throws {
    thrown: Vec<Expr>,
    calls: Vec<(DefId, Vec<Expr>)>,
}

impl Visit for Throws {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Throw(x) => self.thrown.push((**x).clone()),
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => self.calls.push((*d, args.clone())),
            _ => {}
        }
    }
}

/// Adds to `out` what variable `l`, which catches what `body` throws, is bound to: what is thrown
/// there, and what is given to a function that may throw something it was given.
pub(super) fn caught(
    cx: &Ctx,
    body: &Block,
    l: LocalId,
    out: &mut Vec<(Vec<LocalId>, Expr, Bind)>,
) {
    let mut v = Throws::default();
    walk::block(body, &mut v);
    for x in v.thrown {
        out.push((vec![l], x, Bind::Whole));
    }
    let mut seen = FxHashSet::default();
    for (d, args) in v.calls {
        seen.clear();
        if args.iter().any(|a| data(cx, a.ty)) && throws_data(cx, d, 0, &mut seen) {
            out.extend(args.into_iter().map(|a| (vec![l], a, Bind::Held)));
        }
    }
}

/// May the program's function `d` throw an object that holds what it was given?
fn throws_data(cx: &Ctx, d: DefId, depth: u8, seen: &mut FxHashSet<DefId>) -> bool {
    if depth > MAX_DEPTH || in_library(cx, d) || !seen.insert(d) {
        return false;
    }
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    let mut v = Throws::default();
    walk::block(&f.body.block, &mut v);
    v.thrown.iter().any(|x| holds_data(cx, x))
        || (v.calls.iter()).any(|(d, args)| {
            args.iter().any(|a| data(cx, a.ty)) && throws_data(cx, *d, depth + 1, seen)
        })
}

/// Is `x`, thrown, more than an error of texts and numbers?
fn holds_data(cx: &Ctx, x: &Expr) -> bool {
    match &x.kind {
        E::ToDyn { expr, .. } | E::Upcast(expr) | E::WrapSome(expr) => holds_data(cx, expr),
        E::New { def, args, .. } => {
            args.iter().any(|a| data(cx, a.ty)) && constructor(cx, *def).is_some()
        }
        _ => true,
    }
}

/// May a value of `t` be an object?
fn data(cx: &Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    let flat = matches!(
        cx.ty.kind(t),
        TyKind::Str | TyKind::Bool | TyKind::Unit | TyKind::Int(_) | TyKind::Float(_)
    );
    !flat
}
