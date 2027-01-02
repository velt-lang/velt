//! Ways to have one object under two names that no variable tells: a call that gives it twice (`const [a, b] = pair();`,
//! `pair` returning `[n, n]`), a `WeakMap` or `WeakRef` that gives it back, and an error that was thrown with it.

use rustc_hash::FxHashSet;

use super::super::facts::Facts;
use super::super::links::{link_of, Link};
use super::{unshared, Stores};
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S,
};
use crate::visit_ref::{self, Visit};

impl Stores<'_, '_, '_, '_> {
    /// The locals `ls` are bound to parts of what `of` gives: to parts of one object where a function that it calls
    /// gives one twice.
    pub(super) fn relate_twice(&mut self, ls: &[LocalId], of: &Expr) {
        if ls.len() < 2 {
            return;
        }
        let E::Call { callee, .. } = &plain(of).kind else {
            return;
        };
        let fns: Vec<DefId> = match callee {
            Callee::Def(g, _) => vec![*g],
            _ => (self.s.dispatch.targets(of.span).iter())
                .map(|t| t.0)
                .collect(),
        };
        if !fns.into_iter().any(|g| gives_twice(self.cx, g)) {
            return;
        }
        for &l in ls {
            self.r.relate(self.def, l, Link::Part, self.def, ls);
        }
    }

    /// A call of a method of a `WeakMap`: it gives back what was put into it.
    pub(super) fn weakly_held(&mut self, callee: &Callee, args: &[Expr], bits: &[u8]) {
        let (Callee::Def(..), [map, _, value]) = (callee, args) else {
            return;
        };
        if self.cx.weak_root(map.ty).is_none() {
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
        let mut found = Thrown::default();
        visit_ref::block(body, &mut found);
        let mut of = found.values;
        for (g, args) in found.calls {
            let params = thrown_params(self.cx, g);
            of.extend(params.into_iter().filter_map(|i| args.get(i).cloned()));
        }
        for x in of {
            let b = self.mentions(&x);
            self.r.add(self.def, l, b);
            let to = self.sources(&x);
            self.r.relate(self.def, l, link_of(&x), self.def, &to);
            self.relate_made((self.def, l), Link::Part, &x);
        }
    }
}

/// `e` without the shares and the conversions around it.
fn plain(e: &Expr) -> &Expr {
    match &unshared(e).kind {
        E::Upcast(x) | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Downcast(x) => plain(x),
        _ => unshared(e),
    }
}

/// Does function `g` return a literal that names one of its variables twice?
fn gives_twice(cx: &mut Ctx, g: DefId) -> bool {
    let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
        return false;
    };
    let mut lets = Lets::default();
    let mut named: Vec<Vec<(LocalId, crate::hir::TyId)>> = vec![];
    for e in super::super::results(f) {
        let mut x = plain(&e);
        if let E::Local(l, _) = x.kind {
            if lets.0.is_empty() {
                visit_ref::block(&f.body.block, &mut lets);
            }
            match lets.0.iter().find(|(k, _)| *k == l) {
                Some((_, init)) => x = plain(init),
                None => continue,
            }
        }
        if !matches!(
            x.kind,
            E::Tuple(_) | E::ArrayLit(_) | E::AdtLit { .. } | E::New { .. }
        ) {
            continue;
        }
        let mut of = vec![];
        visit_ref::exprs_in(x, &mut |e| {
            if let E::Local(l, _) = e.kind {
                of.push((l, e.ty));
            }
        });
        named.push(of);
    }
    named.into_iter().any(|of| {
        let mut seen = FxHashSet::default();
        of.into_iter().any(|(l, t)| !cx.inert(t) && !seen.insert(l))
    })
}

/// The variables a body declares, each with its value.
#[derive(Default)]
struct Lets(Vec<(LocalId, Expr)>);

impl Visit for Lets {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            self.0.push((*local, init.clone()));
        }
    }
}

/// What a block throws, and the functions it calls by name, with what they get.
#[derive(Default)]
struct Thrown {
    values: Vec<Expr>,
    calls: Vec<(DefId, Vec<Expr>)>,
}

impl Visit for Thrown {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Throw(x) => self.values.push((**x).clone()),
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => self.calls.push((*g, args.clone())),
            _ => {}
        }
    }
}

/// The parameters that function `g` of the program throws, or an error that holds them.
fn thrown_params(cx: &Ctx, g: DefId) -> Vec<usize> {
    let std = cx.scopes[cx.fn_info(g).module].is_std;
    let f: &FnDef = match cx.defs.get(g.0 as usize) {
        Some(Some(Def::Fn(f))) if !std => f,
        _ => return vec![],
    };
    let mut found = Thrown::default();
    visit_ref::block(&f.body.block, &mut found);
    let mut out = vec![];
    for x in &found.values {
        visit_ref::exprs_in(x, &mut |e| {
            if let E::Local(l, _) = e.kind {
                out.extend(f.params.iter().position(|p| p.local == l));
            }
        });
    }
    out.sort_unstable();
    out.dedup();
    out
}
