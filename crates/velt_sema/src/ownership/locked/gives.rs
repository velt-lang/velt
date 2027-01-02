//! What the result of a call may hold of the arguments (#6783): a copy a method makes of its object
//! (`p.copy()`, a function returning `{ n: p.n }`) holds no part of it, and neither does
//! `ps.map((p) => p.copy())`, so both may be stored outside the lock.
//!
//! - A function of the program gives what its body returns ([`Summary::returned`]).
//! - A generic function of std whose result is made of types that only its callbacks return
//!   (`map<U>(f: (x: T) => U): U[]`) gives what those return: it has no other `U`.
//! - One whose result is made of its type parameters (`find(f: (x: T) => boolean): T | undefined` of a `T[]`)
//!   gives a part of the arguments whose types have those: not of what a callback that returns none captured.
//! - Anything else may give any of its arguments, or a part of one.
//!
//! What a `catch` binds is a part of what its `try` block may throw ([`thrown`]).

use rustc_hash::FxHashMap;

use super::facts::Facts;
use super::summary::{bit, bits_of, Summary};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::types::{collect_params, Types};
use crate::visit_ref::{self as visit, Visit};

pub(super) type Sums = FxHashMap<DefId, Summary>;

/// Where the result of a function comes from.
pub(super) enum Results {
    /// Any argument.
    Any,
    /// What its body returns.
    Body,
    /// What the functions passed at these places return.
    Callbacks(Vec<usize>),
    /// The arguments at these places.
    Args(Vec<usize>),
}

/// The arguments among `args`, and the variables, that the result of calling `g` may hold a part
/// of; `None`: any argument.
pub(super) fn held<'e, F: Facts + ?Sized>(
    cx: &mut F,
    sums: &Sums,
    g: DefId,
    args: &'e [Expr],
    captured: &dyn Fn(DefId) -> Vec<LocalId>,
) -> Option<(Vec<&'e Expr>, Vec<LocalId>)> {
    match cx.results(g) {
        Results::Any => None,
        Results::Body => {
            let given = sums.get(&g)?.returned();
            let args = args.iter().enumerate();
            let args = args.filter(|(i, _)| given & bit(*i) != 0);
            Some((args.map(|(_, a)| a).collect(), vec![]))
        }
        Results::Args(at) => {
            let of = args.iter().enumerate().filter(|(i, _)| at.contains(i));
            Some((of.map(|(_, a)| a).collect(), vec![]))
        }
        Results::Callbacks(at) => {
            let mut vars = vec![];
            for i in at {
                match &args.get(i)?.kind {
                    E::Closure(n) => {
                        let of = captured(*n);
                        for b in bits_of(sums.get(n)?.returned()) {
                            // Past the captures: what the closure is given.
                            vars.push(*of.get(b)?);
                        }
                    }
                    E::FnRef(f, _) if sums.get(f)?.returned() == 0 => {}
                    _ => return None,
                }
            }
            Some((vec![], vars))
        }
    }
}

/// The named functions argument `a` passes as values: itself (`f`), or held inside it (`[f]`,
/// `{ cb: f }`, `k ? f : g`). A function a closure there calls is the closure's, not passed.
pub(super) fn passed_fns(a: &Expr) -> Vec<DefId> {
    let mut out = vec![];
    visit::exprs_in(a, &mut |e| {
        if let E::FnRef(g, _) = &e.kind {
            out.push(*g);
        }
    });
    out
}

/// Is `t` a type parameter, or an array, a tuple or an optional of such?
fn plain(ty: &Types, t: TyId) -> bool {
    match ty.kind(t) {
        TyKind::Param(_) => true,
        TyKind::Array(t) | TyKind::Option(t, _) => plain(ty, *t),
        TyKind::Tuple(ts) => ts.iter().all(|&t| plain(ty, t)),
        _ => false,
    }
}

/// [`Results`] of function `g`.
pub(super) fn results(cx: &Ctx, g: DefId) -> Results {
    let Some(info) = cx.try_fn(g) else {
        return Results::Any;
    };
    if !cx.scopes[info.module].is_std {
        return Results::Body;
    }
    let mentions = |t: TyId| {
        let mut out = vec![];
        collect_params(&cx.ty, t, &mut out);
        out
    };
    let made_of = mentions(info.ret);
    // An iterator, or a promise, reads what it was made from later.
    if made_of.is_empty() || !plain(&cx.ty, info.ret) || info.is_async || info.is_generator {
        return Results::Any;
    }
    let any = |t: TyId| mentions(t).iter().any(|p| made_of.contains(p));
    let this = info.this.as_ref().map(|t| t.ty);
    let (mut at, mut from) = (vec![], vec![]);
    for (i, t) in this
        .into_iter()
        .chain(info.params.iter().map(|p| p.ty))
        .enumerate()
    {
        let of = cx.ty.opt_payload(t).unwrap_or(t);
        match cx.ty.kind(of) {
            TyKind::FnPtr { params, ret, .. } if !params.iter().any(|&p| any(p)) => {
                if any(*ret) {
                    at.push(i);
                }
            }
            // It is given such a value, and gives none.
            TyKind::FnPtr { ret, .. } if !any(*ret) => {}
            // What such a callback returns may be what it is given (`reduce`).
            TyKind::FnPtr { .. } => return Results::Any,
            _ if any(t) => from.push(i),
            _ => {}
        }
    }
    match (at.is_empty(), from.is_empty()) {
        (true, true) => Results::Any,
        (false, true) => Results::Callbacks(at),
        (true, false) => Results::Args(from),
        (false, false) => Results::Any,
    }
}

/// Calls `f` on every value of `body` that what it throws may be a part of: a `throw`'s value,
/// what a call is given (it may throw that, or an error holding it), what is awaited, and what a
/// loop runs over.
pub(super) fn thrown(body: &Block, f: &mut dyn FnMut(&Expr)) {
    struct Thrown<'a>(&'a mut dyn FnMut(&Expr));
    impl Visit for Thrown<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::ForOf { iter, .. } = &s.kind {
                (self.0)(iter);
            }
        }
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Throw(x) | E::Await(x) => (self.0)(x),
                E::Call { callee, args } => {
                    if let Callee::Indirect(c) = callee {
                        (self.0)(c);
                    }
                    args.iter().for_each(&mut *self.0);
                }
                E::New { args, .. } => args.iter().for_each(&mut *self.0),
                _ => {}
            }
        }
    }
    visit::block(body, &mut Thrown(f));
}
