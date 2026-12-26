//! What the objects of a body are reached from, for the flow of [`super::confined`]: which of its
//! variables may hold parts of the same objects, and which may be objects something else has too.
//!
//! A variable is this body's own object only where that is seen: made here, or got from one that
//! is, by code this reads. Whatever else it is made from (what a function value, a virtual method
//! or a `yield` returns, a caught error, a mutable module variable, what a function captured) may
//! be an object that the program reaches in another way, so nothing put in it is seen to stay.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, TyId, TyKind};
use crate::ownership::local_closures::walk;

use super::body_parts::{mentions, Mentions, Parts};
use super::confined::{settled, Facts};
use super::holds::library_fn;
use super::targets::{self, Literals, Read};
use super::types;

/// Who else may have an object.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Else {
    #[default]
    Nobody,
    /// A package, in its module variables.
    Library,
    Anyone,
}

/// A body, with what its variables share.
pub(super) struct BodyVars {
    pub(super) f: FnDef,
    pub(super) parts: Parts,
    /// Which variables may hold parts of the same objects: those of one group.
    pub(super) groups: FxHashMap<LocalId, usize>,
    /// The variables whose objects something else may have.
    shared: FxHashMap<LocalId, Else>,
}

impl BodyVars {
    pub(super) fn shared(&self, l: LocalId) -> Else {
        self.shared.get(&l).copied().unwrap_or_default()
    }
}

/// The variables an expression names, also those its closures capture.
pub(super) fn locals_of(cx: &Ctx, m: &Mentions) -> Vec<LocalId> {
    let mut out = m.locals.clone();
    for k in &m.closures {
        if let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] {
            out.extend(f.captures.iter().map(|c| c.outer));
        }
    }
    out
}

/// What the call `c` names, but for the call itself.
pub(super) fn call_mentions(c: &Expr) -> Mentions {
    let mut m = Mentions::default();
    match &c.kind {
        E::Call { callee, args } => {
            args.iter().for_each(|a| walk::expr(a, &mut m));
            if let Callee::Indirect(f) = callee {
                // A constant is called, not changed.
                if !matches!(f.kind, E::Global(_)) {
                    walk::expr(f, &mut m);
                }
            }
        }
        E::New { args, .. } => args.iter().for_each(|a| walk::expr(a, &mut m)),
        _ => {}
    }
    m
}

/// What the arguments `args` of a call name.
pub(super) fn args_mentions(args: &[Expr]) -> Mentions {
    let mut m = Mentions::default();
    args.iter().for_each(|a| walk::expr(a, &mut m));
    m
}

/// The program's function that module constant `g` is (`const get = (…) => …`).
fn constant_fn(cx: &Ctx, g: DefId) -> Option<DefId> {
    if cx.global(g).is_none_or(|v| v.mutable) {
        return None;
    }
    match super::module_installs::initializer(cx, g)?.kind {
        E::Closure(d) | E::FnRef(d, _) if !library_fn(cx, d) => Some(d),
        _ => None,
    }
}

impl Facts {
    /// May a value of type `t` be an object that holds a function? A function is followed where it
    /// captured instead.
    fn object(&mut self, cx: &mut Ctx, t: TyId) -> bool {
        !types::fn_like(cx, settled(cx, t)) && self.holds(cx, t)
    }

    pub(super) fn body(&mut self, cx: &mut Ctx, lits: &Literals, d: DefId) -> Option<Rc<BodyVars>> {
        if let Some(b) = self.bodies.get(&d) {
            return b.clone();
        }
        let f = match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => Some(f.clone()),
            _ => None,
        };
        let b = f.map(|f| Rc::new(self.grouped(cx, lits, f)));
        self.bodies.insert(d, b.clone());
        b
    }

    /// Puts the variables of `f` that may share an object in one group: those a value is made from,
    /// and those given to one call.
    ///
    /// A function is in none: what a call gives it, its body puts where it captured, and that is
    /// followed there (one written as a property of it is not followed: `Flow::call`, `read`).
    fn grouped(&mut self, cx: &mut Ctx, lits: &Literals, f: FnDef) -> BodyVars {
        let mut parts = Parts::default();
        walk::block(&f.body.block, &mut parts);
        let objects: Vec<bool> = (f.body.locals.iter())
            .map(|l| self.object(cx, l.ty))
            .collect();
        let kept = |ls: Vec<LocalId>| -> Vec<LocalId> {
            ls.into_iter().filter(|l| objects[l.0 as usize]).collect()
        };
        // The variables made, those they are made from, and who else has what they are made from.
        let mut binds: Vec<(Vec<LocalId>, Vec<LocalId>, Else)> = vec![];
        // Those changed together, or given to one call.
        let mut mixed: Vec<(Vec<LocalId>, Else)> = vec![];
        let mut made: FxHashSet<LocalId> = f.params.iter().map(|p| p.local).collect();
        made.extend(f.captures.iter().map(|c| c.inner));
        for (ls, e) in &parts.binds {
            made.extend(ls);
            let m = mentions(e);
            let from = self.named(cx, &m);
            binds.push((kept(ls.clone()), kept(locals_of(cx, &m)), from));
        }
        for (place, value) in &parts.assigns {
            let m = mentions(value);
            let from = self.named(cx, &m);
            let of = kept(locals_of(cx, &m));
            if let E::Local(l, _) = place.kind {
                made.insert(l);
                binds.push((kept(vec![l]), of, from));
                continue;
            }
            let at = mentions(place);
            let from = from.max(self.named(cx, &at));
            let mut all = kept(locals_of(cx, &at));
            all.extend(of);
            mixed.push((all, from));
        }
        for c in &parts.calls {
            let m = call_mentions(c);
            let all = kept(locals_of(cx, &m));
            if all.is_empty() {
                continue;
            }
            let from = self.named(cx, &m).max(self.called(cx, lits, c, &m));
            mixed.push((all, from));
        }
        let mut groups: FxHashMap<LocalId, usize> = (0..f.body.locals.len())
            .map(|l| (LocalId(l as u32), l))
            .collect();
        let together: Vec<Vec<LocalId>> = (binds.iter())
            .map(|(ls, of, _)| ls.iter().chain(of).copied().collect())
            .chain(mixed.iter().map(|m| m.0.clone()))
            .collect();
        for ls in together {
            let Some(&first) = ls.first() else { continue };
            let to = groups[&first];
            for l in ls {
                let from = groups[&l];
                if from != to {
                    (groups.values_mut().filter(|x| **x == from)).for_each(|x| *x = to);
                }
            }
        }
        // A variable no statement here makes: a caught error.
        let mut shared: FxHashMap<LocalId, Else> = (0..objects.len())
            .map(|l| LocalId(l as u32))
            .filter(|l| objects[l.0 as usize] && !made.contains(l))
            .map(|l| (l, Else::Anyone))
            .collect();
        for &k in &parts.closures {
            let Some(b) = self.body(cx, lits, k) else {
                continue;
            };
            for c in &b.f.captures {
                if objects[c.outer.0 as usize] {
                    mixed.push((vec![c.outer], b.shared(c.inner)));
                }
            }
        }
        loop {
            let most = |ls: &[LocalId], from: Else| -> Else {
                (ls.iter().filter_map(|l| shared.get(l).copied())).fold(from, Else::max)
            };
            let mut more: Vec<(LocalId, Else)> = vec![];
            for (ls, of, from) in &binds {
                let e = most(of, *from);
                more.extend(ls.iter().map(|&l| (l, e)));
            }
            for (ls, from) in &mixed {
                let e = most(ls, *from);
                if e > Else::Nobody {
                    let at: FxHashSet<usize> = ls.iter().map(|l| groups[l]).collect();
                    let all = groups.iter().filter(|x| at.contains(x.1));
                    more.extend(all.map(|x| (*x.0, e)));
                }
            }
            more.retain(|(l, e)| *e > shared.get(l).copied().unwrap_or_default());
            if more.is_empty() {
                break;
            }
            for (l, e) in more {
                let at = shared.entry(l).or_default();
                *at = e.max(*at);
            }
        }
        BodyVars {
            f,
            parts,
            groups,
            shared,
        }
    }

    /// Who else may have an object that an expression that names `m` is or holds?
    pub(super) fn named(&mut self, cx: &mut Ctx, m: &Mentions) -> Else {
        let mut calls = vec![];
        let mut e = self.names(cx, m, &mut calls);
        for d in calls {
            e = e.max(self.touches(cx, d, true));
        }
        e
    }

    /// [`Facts::named`], but for the program's functions called, which it adds to `calls`.
    fn names(&mut self, cx: &mut Ctx, m: &Mentions, calls: &mut Vec<DefId>) -> Else {
        for &(d, t) in &m.globals {
            // What a constant function holds doesn't change.
            let constant = cx.global(d).is_none_or(|g| !g.mutable) && types::fn_like(cx, t);
            let ours = (cx.global(d)).is_some_and(|g| !cx.modules[g.module].is_std);
            if ours && !constant && self.holds(cx, t) {
                return Else::Anyone;
            }
        }
        let mut e = Else::Nobody;
        for &(g, t) in &m.called {
            if self.object(cx, t) {
                match constant_fn(cx, g) {
                    Some(d) => calls.push(d),
                    None => return Else::Anyone,
                }
            }
        }
        for &(d, t) in &m.calls {
            if !self.object(cx, t) {
                continue;
            }
            match d {
                None => return Else::Anyone,
                Some(d) if !library_fn(cx, d) => calls.push(d),
                // Std's give back what they are given, or something new.
                Some(d) => {
                    if !(cx.try_fn(d)).is_some_and(|f| cx.modules[f.module].is_std) {
                        e = Else::Library;
                    }
                }
            }
        }
        e
    }

    /// May the program's function `d`, or one it calls, put or return an object something else has
    /// too? What `d` itself captured (`captures`) is one.
    fn touches(&mut self, cx: &mut Ctx, d: DefId, captures: bool) -> Else {
        if let Some(&e) = self.touching.get(&(d, captures)) {
            return e;
        }
        let mut most = Else::Nobody;
        let mut seen: FxHashSet<(DefId, bool)> = FxHashSet::default();
        let mut work = vec![(d, captures)];
        while let Some((k, captures)) = work.pop() {
            if !seen.insert((k, captures)) {
                continue;
            }
            if let Some(&e) = self.touching.get(&(k, captures)) {
                most = most.max(e);
                continue;
            }
            let (caught, m) = match &cx.defs[k.0 as usize] {
                Some(Def::Fn(f)) => {
                    let caught: Vec<TyId> = (f.captures.iter())
                        .map(|c| f.body.locals[c.inner.0 as usize].ty)
                        .collect();
                    let mut m = Mentions::default();
                    walk::block(&f.body.block, &mut m);
                    (caught, m)
                }
                _ => {
                    most = Else::Anyone;
                    break;
                }
            };
            if captures && caught.into_iter().any(|t| self.object(cx, t)) {
                most = Else::Anyone;
                break;
            }
            let mut calls = vec![];
            most = most.max(self.names(cx, &m, &mut calls));
            if most == Else::Anyone {
                break;
            }
            work.extend(calls.into_iter().map(|k| (k, true)));
            work.extend(m.closures.iter().map(|&k| (k, false)));
        }
        // None of those it calls does more either.
        if most == Else::Nobody {
            self.touching.extend(seen.into_iter().map(|k| (k, most)));
        }
        self.touching.insert((d, captures), most);
        most
    }

    /// Who else has the objects given to call `c`, which names `m`, once a function it runs put one
    /// of another's in them?
    fn called(&mut self, cx: &mut Ctx, lits: &Literals, c: &Expr, m: &Mentions) -> Else {
        let mut run: Vec<(DefId, bool)> = m.closures.iter().map(|&k| (k, false)).collect();
        run.extend(m.fns.iter().map(|&k| (k, true)));
        match &c.kind {
            E::Call { callee, args } => match callee {
                Callee::Def(k, _) => run.push((*k, true)),
                Callee::Intrinsic(_) => {}
                Callee::Indirect(f) => match cx.ty.kind(f.ty).clone() {
                    TyKind::FnPtr { params, .. } => {
                        let fs = targets::program_values(cx, lits, &params, Read::Typed);
                        run.extend(fs.into_iter().map(|k| (k, true)));
                    }
                    _ => return Else::Anyone,
                },
                slot => {
                    let recv = args.first().map(|a| a.ty);
                    match targets::targets_for(cx, lits, slot, recv) {
                        Some(fs) => run.extend(fs.into_iter().map(|(k, _)| (k, true))),
                        None => return Else::Anyone,
                    }
                }
            },
            E::New { def, .. } => {
                run.extend(super::reach::constructor(cx, *def).map(|k| (k, true)));
            }
            _ => {}
        }
        let mut e = Else::Nobody;
        for (k, captures) in run {
            if !library_fn(cx, k) {
                e = e.max(self.touches(cx, k, captures));
            }
        }
        e
    }
}
