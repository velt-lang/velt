//! What the bodies of a callback say of their objects ([`Origins`]), found in one walk.

use super::super::super::both::Ways;
use super::super::super::facts::Facts;
use super::super::super::regions::Regions;
use super::super::super::short_name;
use super::super::super::summary::{outer_mode, Summaries};
use super::super::twice::{gives_one, thrown_by, Thrown};
use super::{literal, plain, raw_path, Origins, Step};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Pat, PatKind, Stmt, StmtKind as S,
    UseMode,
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
                    let k = self.keyed(place);
                    self.out.writes.push(((self.body, k), false));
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
                let weak = self.cx.is_weak_class(*def) && args.len() == 1;
                if weak {
                    self.out.ones.insert(e.span);
                }
                let held = if weak { vec![0] } else { held };
                let counted = held.into_iter().filter(|i| !self.cx.inert(args[*i].ty));
                let counted = counted.collect();
                self.out.held.insert(e.span, counted);
            }
            E::Call { callee, args } => self.call(e, callee, args),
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
    /// `place` with its variable as the body that declares it knows it.
    fn keyed(&self, place: &Expr) -> Expr {
        let mut place = place.clone();
        let mut x = &mut place;
        loop {
            match &mut x.kind {
                E::Local(l, _) => {
                    *l = self.r.key((self.body, *l)).1;
                    return place;
                }
                E::Field { base, .. } | E::Index { base, .. } => x = base,
                E::UnwrapSome(b, _) | E::Downcast(b) | E::Upcast(b) | E::WrapSome(b) => x = b,
                _ => return place,
            }
        }
    }

    fn put(&mut self, into: &Expr, value: &Expr) {
        let Some((l, path)) = raw_path(into) else {
            return;
        };
        let k = self.r.key((self.body, l));
        let to = match path.is_empty() {
            true => &mut self.out.puts,
            false => &mut self.out.inside,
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
        let Some(recv) = args.first() else { return };
        let name = match callee {
            Callee::Def(g, _) if self.cx.scopes[self.cx.fn_info(*g).module].is_std => {
                short_name(self.cx, *g)
            }
            _ => None,
        };
        if let (Some("at" | "get"), [_, n]) = (name.as_deref(), args) {
            self.out.at.extend(literal(n).map(|n| (e.span, n)));
        }
        // (Another value by the same key.)
        if name.as_deref() == Some("set") {
            let place = self.keyed(recv);
            self.out.writes.push(((self.body, place), true));
        }
        let adds = matches!(callee, Callee::Intrinsic(Intrinsic::ArrayPush))
            || matches!(name.as_deref(), Some("push" | "set" | "add"));
        match (adds, args) {
            (true, [_, .., value]) => self.put(recv, value),
            _ if matches!(callee, Callee::Intrinsic(_)) => {}
            _ => {
                for a in args {
                    if outer_mode(a) == Some(UseMode::BorrowMut) {
                        let place = self.keyed(a);
                        self.out.writes.push(((self.body, place), true));
                    }
                }
            }
        }
    }
}
