//! Ways to have one object under two names that no variable tells: a call that gives it twice (`const [a, b] = pair();`,
//! `pair` returning `[n, n]`), a `WeakMap` or `WeakRef` that gives it back, and an error that was thrown with it.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::super::facts::Facts;
use super::super::links::Link;
use super::super::regions::{pat_locals, Regions};
use super::proved::plain;
use super::{unshared, Stores};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId,
};
use crate::visit_ref::{self, Visit};

/// So many calls within one another are followed.
const MAX_DEPTH: u32 = 4;

impl Stores<'_, '_, '_, '_> {
    /// The locals `ls` are bound to parts of what `of` gives: to parts of one object where a function that it calls
    /// gives one twice.
    pub(super) fn relate_twice(&mut self, ls: &[LocalId], of: &Expr) {
        if ls.len() < 2 || self.r.plain {
            return;
        }
        if !self.names_twice(of) {
            return;
        }
        for &l in ls {
            self.r.relate(self.def, l, Link::Part, self.def, ls);
        }
    }

    /// May `of`, or an element of it where it is written there, hold one object twice?
    fn names_twice(&mut self, of: &Expr) -> bool {
        let x = plain(of);
        match &x.kind {
            E::Call { callee, .. } => {
                let fns: Vec<DefId> = match callee {
                    Callee::Def(g, _) => vec![*g],
                    _ => (self.s.dispatch.targets(x.span).iter())
                        .map(|t| t.0)
                        .collect(),
                };
                fns.into_iter().any(|g| gives_twice(self.cx, g, 0))
            }
            E::ArrayLit(xs) => xs.iter().any(|x| self.names_twice(x)),
            _ => false,
        }
    }

    /// A call of a method of a `WeakMap`: it gives back what was put into it.
    pub(super) fn weakly_held(&mut self, callee: &Callee, args: &[Expr], bits: &[u8]) {
        let (Callee::Def(..), [map, _, value]) = (callee, args) else {
            return;
        };
        if self.r.plain || self.cx.weak_root(map.ty).is_none() {
            return;
        }
        for l in self.sources_of_weak(map) {
            self.r.add(self.def, l, bits[2]);
            let to = self.sources(value);
            self.r.relate(self.def, l, Link::Holds, self.def, &to);
            self.relate_made((self.def, l), Link::Holds, value);
        }
    }

    fn sources_of_weak(&self, map: &Expr) -> Vec<LocalId> {
        let root = crate::body::places::place_root(unshared(map));
        root.into_iter().collect()
    }

    /// `l` binds what `body` throws: what is thrown there, or by a function called there that throws what it gets.
    pub(super) fn caught(&mut self, l: LocalId, body: &Block) {
        if self.r.plain {
            return;
        }
        let mut found = Thrown::default();
        visit_ref::block(body, &mut found);
        let mut of: Vec<(DefId, Expr)> =
            (found.values.into_iter()).map(|x| (self.def, x)).collect();
        for (g, args) in found.calls {
            let params = thrown_params(self.cx, g, 0);
            let given = params.into_iter().filter_map(|i| args.get(i).cloned());
            of.extend(given.map(|x| (self.def, x)));
        }
        // What the closures throw that are called there, or given to a call.
        let mut closures = found.closures;
        for at in found.named {
            closures.extend(self.r.closures.get(&at).into_iter().flatten());
        }
        for n in closures {
            let thrown = self.r.thrown.get(&n).cloned();
            of.extend(
                thrown
                    .iter()
                    .flat_map(|xs| xs.iter().map(|x| (n, x.clone()))),
            );
        }
        for (d, x) in of {
            let b = self.r.mentions(self.cx, d, &x);
            self.r.add(self.def, l, b);
            let mut held = vec![];
            self.held_by(d, &x, &mut vec![], &mut held);
            for (d, k) in held {
                self.r.relate(self.def, l, Link::Part, d, &[k]);
            }
        }
    }
}

/// Does function `g` give one object only in all it returns, under more than one name: in a literal, a list filled by
/// `push`, or by what another function gives that does?
pub(super) fn gives_one(cx: &mut Ctx, g: DefId, depth: u32) -> bool {
    if depth > MAX_DEPTH || cx.scopes[cx.fn_info(g).module].is_std {
        return false;
    }
    let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return false;
    };
    let mut lets = Lets::default();
    lets.find(f);
    let init = |l: LocalId| {
        lets.each
            .iter()
            .find(|(k, _)| *k == l)
            .map(|(_, x)| plain(x))
    };
    // The variable that `e` is, or the one that it is another name of.
    let named = |e: &Expr| {
        let mut e = plain(e);
        for _ in 0..MAX_DEPTH {
            match e.kind {
                E::Local(l, _) => match init(l) {
                    Some(x) if matches!(x.kind, E::Local(..)) => e = x,
                    _ => return Some(l),
                },
                _ => return None,
            }
        }
        None
    };
    let mut elements: Vec<(Vec<TyId>, bool)> = vec![];
    let mut calls: Vec<DefId> = vec![];
    for e in super::super::results(f) {
        let mut x = plain(&e);
        let mut of: Vec<&Expr> = vec![];
        if let E::Local(l, _) = x.kind {
            if lets.assigned.contains(&l) {
                return false;
            }
            of.extend(lets.pushed.iter().filter(|(k, _)| *k == l).map(|(_, x)| x));
            match init(l) {
                Some(init) => x = init,
                None => return false,
            }
        }
        match &x.kind {
            E::Call {
                callee: Callee::Def(h, _),
                ..
            } if of.is_empty() => {
                calls.push(*h);
                continue;
            }
            E::Tuple(xs) | E::ArrayLit(xs) | E::AdtLit { fields: xs, .. } => of.extend(xs),
            _ => return false,
        }
        let names: Vec<Option<LocalId>> = of.iter().map(|x| named(x)).collect();
        // Parts of what one call gives.
        let parts = lets
            .parts
            .iter()
            .find(|(ls, _)| names.iter().all(|l| l.is_some_and(|l| ls.contains(&l))));
        if let (Some((_, init)), true) = (parts, names.len() > 1) {
            if let E::Call {
                callee: Callee::Def(h, _),
                ..
            } = &plain(init).kind
            {
                calls.push(*h);
                continue;
            }
        }
        let first = names.first().copied().flatten();
        let one = first.is_some_and(|l| !lets.assigned.contains(&l))
            && names.len() > 1
            && names.iter().all(|n| *n == first);
        elements.push((of.iter().map(|x| x.ty).collect(), one));
    }
    let any = !elements.is_empty() || !calls.is_empty();
    any && elements
        .into_iter()
        .all(|(tys, one)| one && tys.iter().all(|t| !cx.inert(*t)))
        && calls
            .into_iter()
            .all(|h| h != g && gives_one(cx, h, depth + 1))
}

/// What a `try` block in body `d` throws, by what is thrown there and in what it calls: two where that isn't told.
pub(super) fn thrown_by(cx: &Ctx, r: &Regions, d: DefId, found: Thrown) -> Vec<(DefId, Expr)> {
    let mut out: Vec<(DefId, Expr)> = found.values.into_iter().map(|x| (d, x)).collect();
    for (g, args) in found.calls {
        if thrown_params(cx, g, 0).is_empty() {
            continue;
        }
        match throws_param(cx, g, 0).and_then(|i| args.get(i)) {
            Some(x) => out.push((d, x.clone())),
            None => return vec![],
        }
    }
    let mut closures = found.closures;
    for at in found.named {
        closures.extend(r.closures.get(&at).into_iter().flatten());
    }
    closures.sort_unstable();
    closures.dedup();
    for n in closures {
        let thrown = r.thrown.get(&n).into_iter().flat_map(|xs| xs.iter());
        out.extend(thrown.map(|x| (n, x.clone())));
    }
    out
}

/// The one parameter that function `g` throws an error with, if that is all it throws of what it is given.
fn throws_param(cx: &Ctx, g: DefId, depth: u32) -> Option<usize> {
    let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return None;
    };
    if depth > MAX_DEPTH {
        return None;
    }
    let param = |e: &Expr| match plain(e).kind {
        E::Local(l, _) => f.params.iter().position(|p| p.local == l),
        _ => None,
    };
    let mut found = Thrown::default();
    visit_ref::block(&f.body.block, &mut found);
    let mut of = vec![];
    for x in &found.values {
        match &plain(x).kind {
            E::New { args, .. } => {
                let named = args.iter().filter(|a| names_param(f, a));
                let counted: Vec<&Expr> = named.collect();
                if let [one] = counted[..] {
                    of.push(param(one)?);
                }
            }
            _ => return None,
        }
    }
    for (h, args) in found.calls {
        if h != g && !thrown_params(cx, h, depth + 1).is_empty() {
            let i = throws_param(cx, h, depth + 1)?;
            of.push(param(args.get(i)?)?);
        }
    }
    match of[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// Does function `g` return one of its variables twice: in a literal, a list filled by `push`, or what another function
/// gives that does?
pub(super) fn gives_twice(cx: &mut Ctx, g: DefId, depth: u32) -> bool {
    let std = cx.scopes[cx.fn_info(g).module].is_std;
    let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return false;
    };
    if std || depth > MAX_DEPTH {
        return false;
    }
    let mut lets = Lets::default();
    // Each result: the variables that it names, and the functions that it is given by.
    let mut named: Vec<Vec<(LocalId, TyId)>> = vec![];
    let mut calls: Vec<DefId> = vec![];
    for e in super::super::results(f) {
        let mut x = plain(&e);
        let mut of = vec![];
        if let E::Local(l, _) = x.kind {
            lets.find(f);
            let pushed = lets.pushed.iter().filter(|(k, _)| *k == l);
            pushed.for_each(|(_, x)| locals(x, &mut of));
            if let Some((_, init)) = lets.each.iter().find(|(k, _)| *k == l) {
                x = plain(init);
            }
        }
        match &x.kind {
            E::Call {
                callee: Callee::Def(h, _),
                ..
            } => calls.push(*h),
            E::Tuple(_) | E::ArrayLit(_) | E::AdtLit { .. } | E::New { .. } => {
                locals(x, &mut of);
                if of.len() > 1 {
                    lets.find(f);
                }
                // Two names of parts of one call's result.
                for (ls, init) in &lets.parts {
                    let both = of.iter().filter(|(l, _)| ls.contains(l)).count() > 1;
                    if let (
                        true,
                        E::Call {
                            callee: Callee::Def(h, _),
                            ..
                        },
                    ) = (both, &plain(init).kind)
                    {
                        calls.push(*h);
                    }
                }
            }
            _ => {}
        }
        named.push(of);
    }
    let twice = named.into_iter().any(|of| {
        let mut seen = FxHashSet::default();
        of.into_iter().any(|(l, t)| !cx.inert(t) && !seen.insert(l))
    });
    twice
        || calls
            .into_iter()
            .any(|h| h != g && gives_twice(cx, h, depth + 1))
}

/// The variables `e` names, each with its type.
fn locals(e: &Expr, out: &mut Vec<(LocalId, TyId)>) {
    visit_ref::exprs_in(e, &mut |e| {
        if let E::Local(l, _) = e.kind {
            out.push((l, e.ty));
        }
    });
}

/// The variables a body declares, each with its value; those declared as parts of one; and what is pushed into one.
#[derive(Default)]
struct Lets {
    each: Vec<(LocalId, Expr)>,
    parts: Vec<(Vec<LocalId>, Expr)>,
    pushed: Vec<(LocalId, Expr)>,
    assigned: Vec<LocalId>,
    found: bool,
}

impl Lets {
    fn find(&mut self, f: &FnDef) {
        if !std::mem::replace(&mut self.found, true) {
            visit_ref::block(&f.body.block, self);
        }
    }
}

impl Visit for Lets {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => self.each.push((*local, init.clone())),
            S::LetPat { pat, init } => {
                let mut ls = vec![];
                pat_locals(pat, &mut ls);
                self.parts.push((ls, (**init).clone()));
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.assigned.push(l);
            }
        }
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayPush),
            args,
        } = &e.kind
        else {
            return;
        };
        if let [list, value] = &args[..] {
            if let E::Local(l, _) = unshared(list).kind {
                self.pushed.push((l, value.clone()));
            }
        }
    }
}

/// What a block throws, and the functions it calls by name, with what they get.
#[derive(Default)]
pub(super) struct Thrown {
    values: Vec<Expr>,
    calls: Vec<(DefId, Vec<Expr>)>,
    /// The closures written there, and where a function value is called or given to a call.
    closures: Vec<DefId>,
    named: Vec<Span>,
}

impl Visit for Thrown {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Throw(x) => self.values.push((**x).clone()),
            E::Closure(n) => self.closures.push(*n),
            E::Call { callee, args } => {
                match callee {
                    Callee::Def(g, _) => self.calls.push((*g, args.clone())),
                    Callee::Indirect(f) => self.named.push(f.span),
                    _ => {}
                }
                self.named.extend(args.iter().map(|a| a.span));
            }
            _ => {}
        }
    }
}

/// The parameters that function `g` of the program throws, or an error that holds them, also through the functions it
/// calls by name.
fn thrown_params(cx: &Ctx, g: DefId, depth: u32) -> Vec<usize> {
    let std = cx.scopes[cx.fn_info(g).module].is_std;
    let f: &FnDef = match cx.defs.get(g.0 as usize) {
        Some(Some(Def::Fn(f))) if !std && depth <= MAX_DEPTH => f,
        _ => return vec![],
    };
    let mut found = Thrown::default();
    visit_ref::block(&f.body.block, &mut found);
    let mut values = found.values;
    for (h, args) in found.calls {
        if h != g && args.iter().any(|a| names_param(f, a)) {
            let params = thrown_params(cx, h, depth + 1);
            values.extend(params.into_iter().filter_map(|i| args.get(i).cloned()));
        }
    }
    let mut named = vec![];
    values.iter().for_each(|x| locals(x, &mut named));
    let mut out: Vec<usize> = (named.iter())
        .filter_map(|(l, _)| f.params.iter().position(|p| p.local == *l))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn names_param(f: &FnDef, e: &Expr) -> bool {
    let mut named = vec![];
    locals(e, &mut named);
    named
        .iter()
        .any(|(l, _)| f.params.iter().any(|p| p.local == *l))
}
