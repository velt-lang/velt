//! What the bodies of a callback say of their objects ([`Origins`]), found in one walk.

use velt_common::Span;

use super::super::super::both::Ways;
use super::super::super::facts::Facts;
use super::super::super::regions::Regions;
use super::super::super::short_name;
use super::super::super::summary::{outer_mode, Summaries};
use super::super::twice::{gives_one, gives_twice, thrown_by, Thrown};
use super::{literal, plain, rooted, Origins, Step};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Pat, PatKind, Stmt, StmtKind as S,
    TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

impl Origins {
    pub(in super::super) fn of(
        cx: &mut Ctx,
        r: &Regions,
        s: &Summaries,
        bodies: &[(DefId, FnDef)],
    ) -> Origins {
        let mut found = Find {
            cx,
            r,
            s,
            body: r.callback,
            out: Origins::default(),
        };
        for (d, f) in bodies {
            found.body = *d;
            visit_ref::block(&f.body.block, &mut found);
            found.out.ways.insert(*d, Ways::of(&f.body.block));
        }
        found.out
    }
}

struct Find<'a, 'r, 's, 'm> {
    cx: &'a mut Ctx<'m>,
    r: &'r Regions,
    s: &'s Summaries,
    body: DefId,
    out: Origins,
}

impl Find<'_, '_, '_, '_> {
    /// The variables of `p`, bound to parts `path` of `of`.
    fn bind(&mut self, p: &Pat, of: &Expr, path: &[Step]) {
        let with = |s: Step| [path, &[s]].concat();
        match &p.kind {
            PatKind::Binding(l, _) => {
                let k = self.r.key((self.body, *l));
                let part = ((self.body, of.clone()), path.to_vec());
                self.out.parts.insert(k, part);
            }
            PatKind::Adt { fields } => {
                for (i, q) in fields {
                    self.bind(q, of, &with(Step::Field(*i)));
                }
            }
            PatKind::Tuple(ps) | PatKind::Array { elems: ps, .. } => {
                for (i, q) in ps.iter().enumerate() {
                    self.bind(q, of, &with(Step::Index(i as u128)));
                }
                if let PatKind::Array { rest: Some(l), .. } = &p.kind {
                    // (Of a call that gives one object, the rest has that one.)
                    let k = self.r.key((self.body, *l));
                    if self.out.ones.contains(&plain(of).span) && path.is_empty() {
                        let part = ((self.body, of.clone()), with(Step::One));
                        self.out.parts.insert(k, part);
                    }
                }
            }
            PatKind::Some(q) => self.bind(q, of, path),
            _ => {}
        }
    }

    /// Does closure `f` return a literal of one variable only?
    fn closure_gives_one(&mut self, f: &Expr) -> bool {
        let Some([n]) = self.r.closures.get(&f.span).map(Vec::as_slice) else {
            return false;
        };
        let Some([x]) = self.r.results.get(n).map(|xs| &xs[..]) else {
            return false;
        };
        let (E::Tuple(xs) | E::ArrayLit(xs) | E::AdtLit { fields: xs, .. }) = &plain(x).kind else {
            return false;
        };
        let named = |x: &Expr| match plain(x).kind {
            E::Local(l, _) => Some(l),
            _ => None,
        };
        let first = xs.first().and_then(named);
        first.is_some() && xs.len() > 1 && xs.iter().all(|x| named(x) == first)
    }

    /// Notes the calls of `of` that give one object only, before what is bound to parts of it is.
    fn note_ones(&mut self, of: &Expr) {
        let x = plain(of);
        match &x.kind {
            E::Call { callee, .. } => {
                let one = match callee {
                    Callee::Def(g, _) => gives_one(self.cx, *g, 0),
                    Callee::Indirect(f) => self.closure_gives_one(f),
                    _ => {
                        let fns = self.s.dispatch.targets(x.span);
                        !fns.is_empty() && fns.iter().all(|t| gives_one(self.cx, t.0, 0))
                    }
                };
                if one {
                    self.out.ones.insert(x.span);
                }
            }
            E::ArrayLit(xs) => xs.iter().for_each(|x| self.note_ones(x)),
            _ => {}
        }
    }
}

impl Visit for Find<'_, '_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                self.note_ones(init);
                let k = self.r.key((self.body, *local));
                self.out.inits.insert(k, (self.body, init.clone()));
            }
            S::LetPat { pat, init } => {
                self.note_ones(init);
                self.bind(pat, init, &[]);
            }
            S::ForOf { binding, iter, .. } => {
                self.note_ones(iter);
                // (A generator runs the program's code between the turns.)
                let list = matches!(self.cx.ty.kind(iter.ty), TyKind::Array(_));
                let std = matches!(&plain(iter).kind, E::Call { callee: Callee::Def(g, _), .. }
                    if self.cx.scopes[self.cx.fn_info(*g).module].is_std);
                if !list && !std {
                    self.out.writes.push((self.body, iter.span));
                }
                // (Of a list written there, each element is a call of its own that gives one object.)
                let list = match &plain(iter).kind {
                    E::ArrayLit(xs) => xs.clone(),
                    _ => vec![],
                };
                let ones =
                    !list.is_empty() && list.iter().all(|x| self.out.ones.contains(&plain(x).span));
                match ones {
                    true => self.bind(binding, &list[0], &[]),
                    false => self.bind(binding, iter, &[Step::Each(s.span)]),
                }
            }
            S::Try {
                body,
                catch: Some((Some(l), _)),
                ..
            } => {
                let mut found = Thrown::default();
                visit_ref::block(body, &mut found);
                let of = thrown_by(self.cx, self.r, self.body, found);
                if let [one] = &of[..] {
                    let end = Span {
                        lo: body.span.hi,
                        ..body.span
                    };
                    self.out.caught.insert(one.1.span, (self.body, end));
                    let k = self.r.key((self.body, *l));
                    self.out.thrown.insert(k, one.clone());
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
                E::Local(l, _) => {
                    self.out.assigned.insert(self.r.key((self.body, *l)));
                }
                _ => {
                    if !self.cx.inert(place.ty) {
                        self.out.writes.push((self.body, e.span));
                    }
                    if matches!(place.kind, E::Index { .. }) && !self.cx.inert(place.ty) {
                        self.out.moves.push((self.body, e.span));
                    }
                    if let E::Assign { place, value } = &e.kind {
                        self.put(place_base(place), value);
                    }
                }
            },
            E::Match { scrutinee, arms } => {
                self.note_ones(scrutinee);
                for a in arms {
                    self.bind(&a.pat, scrutinee, &[]);
                }
            }
            E::New { def, args, .. } => {
                let held = self.s.held(e.span, args.len());
                self.note_plain(args);
                let weak = self.cx.is_weak_class(*def) && args.len() == 1;
                if weak {
                    self.out.ones.insert(e.span);
                }
                let held = if weak { vec![0] } else { held };
                let counted = held.into_iter().filter(|i| !self.cx.inert(args[*i].ty));
                let counted: Vec<usize> = counted.collect();
                // (A constructor that gets an object may change it, or what that leads to.)
                if args.iter().any(|a| !self.cx.inert(a.ty)) && !weak {
                    self.out.writes.push((self.body, e.span));
                }
                self.out.held.insert(e.span, counted);
            }
            E::Call { callee, args } => self.call(e, callee, args),
            E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => self.note_plain(xs),
            _ => {}
        }
    }
}

/// The object that `place` is a field or an element of.
fn place_base(place: &Expr) -> &Expr {
    match &place.kind {
        E::Field { base, .. } | E::Index { base, .. } => base,
        _ => place,
    }
}

impl Find<'_, '_, '_, '_> {
    fn note_plain(&mut self, xs: &[Expr]) {
        for x in xs {
            if self.cx.inert(x.ty) {
                self.out.plain.insert(x.ty);
            }
        }
    }

    fn put(&mut self, into: &Expr, value: &Expr) {
        let Some((l, part)) = rooted(into) else {
            return;
        };
        let k = self.r.key((self.body, l));
        let to = match part {
            false => &mut self.out.puts,
            true => &mut self.out.inside,
        };
        let at = (self.body, value.clone());
        to.entry(k).or_default().push(at);
    }

    fn call(&mut self, e: &Expr, callee: &Callee, args: &[Expr]) {
        if let Callee::Indirect(f) = callee {
            for n in self.r.closures.get(&f.span).into_iter().flatten() {
                let call = (self.body, e.span, args.to_vec());
                self.out.calls.entry(*n).or_default().push(call);
            }
        }
        let name = match callee {
            Callee::Def(g, _) if self.cx.scopes[self.cx.fn_info(*g).module].is_std => {
                short_name(self.cx, *g)
            }
            _ => None,
        };
        if let (Some("at" | "get"), [_, n]) = (name.as_deref(), args) {
            self.out.at.extend(literal(n).map(|n| (e.span, n)));
        }
        // (Of a list only: a map's method is given the key too, and the map.)
        let list = args
            .first()
            .filter(|x| matches!(self.cx.ty.kind(x.ty), TyKind::Array(_)));
        if let (Some(list), Some(name)) = (list, name.as_deref()) {
            if ["find", "findLast", "at", "pop", "shift"].contains(&name) {
                self.out.elements.insert(e.span);
            }
            if let ("forEach" | "map" | "filter" | "find" | "some" | "every", [_, f]) = (name, args)
            {
                if let E::Closure(n) = f.kind {
                    let list = (self.body, list.clone());
                    self.out.turns.insert(n, (list, e.span));
                }
            }
        }
        let array = |cx: &Ctx, x: &Expr| matches!(cx.ty.kind(x.ty), TyKind::Array(_));
        let taken = args
            .iter()
            .any(|a| array(self.cx, a) && outer_mode(a) == Some(UseMode::BorrowMut));
        if taken && !matches!(callee, Callee::Intrinsic(Intrinsic::ArrayPush)) {
            self.out.moves.push((self.body, e.span));
        }
        if let Callee::Def(g, _) = callee {
            if name.is_none() && !self.cx.inert(e.ty) && gives_twice(self.cx, *g, 0) {
                self.out.twice.insert(e.span);
            }
        }
        if self.writes(callee, name.as_deref(), args) {
            self.out.writes.push((self.body, e.span));
        }
        if let Callee::Def(g, _) = callee {
            let Some(s) = self.s.get(*g) else { return };
            if s.gives != 0 && s.gives == s.returned() {
                self.out.gives.insert(e.span);
            }
        }
        let adds = matches!(callee, Callee::Intrinsic(Intrinsic::ArrayPush))
            || matches!(name.as_deref(), Some("push" | "set" | "add"));
        if let (true, [recv, .., value]) = (adds, args) {
            self.put(recv, value);
        }
    }

    /// May this call give a field or an element of some object of the callback another value? Not `push`, which only
    /// adds one, a few of the library's that only read, and a function that is given plain values only.
    fn writes(&mut self, callee: &Callee, name: Option<&str>, args: &[Expr]) -> bool {
        match callee {
            // (Those that change an array take it so; those that call a function, or a member of an `any`, may do all.)
            Callee::Intrinsic(Intrinsic::ArrayPush) => false,
            Callee::Intrinsic(i) => {
                let calls = matches!(
                    i,
                    Intrinsic::AnyCall
                        | Intrinsic::AnyApply
                        | Intrinsic::AnyApplyThis
                        | Intrinsic::AnySet
                        | Intrinsic::AnySetIndex
                        | Intrinsic::GeneratorResumeWith
                        | Intrinsic::MutexWith
                        | Intrinsic::LockRead
                );
                calls
                    || args
                        .iter()
                        .any(|a| outer_mode(a) == Some(UseMode::BorrowMut))
            }
            Callee::Def(..) => {
                let reads = [
                    "at", "get", "has", "deref", "values", "keys", "entries", "slice",
                ];
                let only = name.is_some_and(|n| reads.contains(&n));
                !only && args.iter().any(|a| !self.cx.inert(a.ty))
            }
            _ => true,
        }
    }
}
