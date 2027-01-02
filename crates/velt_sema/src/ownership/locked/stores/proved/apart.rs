//! Are the objects of two stores known to be two? What a callback puts into the locked value and what it puts outside
//! may be one object wherever that isn't so.

use velt_common::Span;

use super::super::super::regions::{Key, Regions};
use super::{plain, At, Id, Origins, Root, Step, Went, MAX_DEPTH};
use crate::hir::{Callee, DefId, ExprKind as E, PatKind};

impl Origins {
    /// May `value`, stored at its place, share something with what `other` stored on the other side? Not where each is
    /// known by a path and the paths part, or only one of the two stores runs.
    pub(in super::super) fn may_meet(&self, r: &Regions, value: &At, other: &Went) -> bool {
        let others = self.stored_at(r, &other.value, 0);
        self.stored_at(r, value, 0).iter().any(|(a, a_at)| {
            let of = self.known(r, a, 0);
            others.iter().any(|(b, b_at)| {
                let way = self.ways.get(&a_at.0).filter(|_| a_at.0 == b_at.0);
                if way.is_some_and(|w| w.exclude(a_at.1, b_at.1)) {
                    return false;
                }
                match (&of, &self.known(r, b, 0)) {
                    (Some(a), Some(b)) => {
                        a.iter().any(|a| b.iter().any(|b| self.parts_of_one(a, b)))
                    }
                    _ => true,
                }
            })
        })
    }

    /// May `a` be `b`, or a part of it, or `b` of `a`?
    fn parts_of_one(&self, a: &Id, b: &Id) -> bool {
        // (What was at one index may be at another one later.)
        let told = |(a, b): (&Step, &Step)| {
            let steps = (a, b);
            let two = matches!(
                steps,
                (Step::Field(_), Step::Field(_)) | (Step::Index(_), Step::Index(_))
            );
            two && a != b
        };
        let differ = a.path.iter().zip(&b.path).any(told);
        a.root == b.root && !(differ && !self.moved(a.read, b.read))
    }

    /// May an element of a list be at another index at `b` than at `a`?
    fn moved(&self, a: (DefId, Span), b: (DefId, Span)) -> bool {
        let (lo, hi) = (a.1.lo.min(b.1.lo), a.1.hi.max(b.1.hi));
        let between = |(d, w): &(DefId, Span)| *d != a.0 || w.hi > lo && w.lo < hi;
        a.0 != b.0 && !self.moves.is_empty() || self.moves.iter().any(between)
    }

    /// The stores that the store of `value` may be, with where each is made: of a parameter of a closure, at its calls.
    fn stored_at(&self, r: &Regions, value: &At, depth: u32) -> Vec<(At, (DefId, Span))> {
        let here = vec![(value.clone(), (value.0, value.1.span))];
        let E::Local(l, _) = plain(&value.1).kind else {
            return here;
        };
        let k = r.key((value.0, l));
        let n = r
            .params
            .get(&k.0)
            .and_then(|ps| ps.iter().position(|p| *p == k.1));
        let (Some(n), true, true) = (n, r.called_with(k), depth < MAX_DEPTH) else {
            return here;
        };
        let mut out = vec![];
        for (d, at, args) in self.calls.get(&k.0).into_iter().flatten() {
            if let Some(a) = args.get(n) {
                let more = self.stored_at(r, &(*d, a.clone()), depth + 1);
                out.extend(more.into_iter().map(|(v, s)| match s == (*d, a.span) {
                    true => (v, (*d, *at)),
                    false => (v, s),
                }));
            }
        }
        out
    }

    /// Some element of `list`.
    fn an_element(&self, r: &Regions, list: &At, at: Span, depth: u32) -> Option<Vec<Id>> {
        let mut of = self.known(r, list, depth + 1)?;
        of.iter_mut().for_each(|i| i.path.push(Step::Each(at)));
        Some(of)
    }

    /// What parameter `n` of closure `k.0` is given: at its calls, or by the library's method it is given to.
    fn known_param(&self, r: &Regions, k: Key, n: usize, depth: u32) -> Option<Vec<Id>> {
        if let (Some((list, at)), 0) = (self.turns.get(&k.0), n) {
            return self.an_element(r, list, *at, depth);
        }
        if !r.called_with(k) {
            return None;
        }
        let mut out = vec![];
        for (d, _, args) in self.calls.get(&k.0)? {
            out.extend(self.known(r, &(*d, args.get(n)?.clone()), depth + 1)?);
        }
        Some(out)
    }

    /// All the objects that `e` may be, by their paths; `None` where that isn't known.
    fn known(&self, r: &Regions, at: &At, depth: u32) -> Option<Vec<Id>> {
        let (d, e) = (at.0, plain(&at.1));
        if depth > MAX_DEPTH {
            return None;
        }
        let whole = |root: Root| Id {
            root,
            path: vec![],
            read: (d, e.span),
            thrown: None,
            inner: false,
        };
        match &e.kind {
            E::Local(l, _) => {
                let k = r.key((d, *l));
                if self.assigned.contains(&k) {
                    return None;
                }
                if let Some(n) =
                    (r.params.get(&k.0)).and_then(|ps| ps.iter().position(|p| *p == k.1))
                {
                    return self.known_param(r, k, n, depth);
                }
                let mut out = vec![whole(Root::Local(k))];
                if let Some(x) = self.inits.get(&k) {
                    out.extend(self.known(r, x, depth + 1)?);
                } else if let Some((of, steps)) = self.parts.get(&k) {
                    let of = self.known(r, of, depth + 1)?;
                    out.extend(self.ids(r, at, 0));
                    out.extend(of.into_iter().map(|mut i| {
                        i.path.extend(steps);
                        i
                    }));
                } else if r.homes.contains(&k) || self.thrown.contains_key(&k) {
                    return None;
                }
                Some(out)
            }
            E::New { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::AdtLit { fields: xs, .. } => {
                let mut out = vec![whole(Root::Call(e.span))];
                for x in xs {
                    if !self.plain.contains(&x.ty) {
                        out.extend(self.known(r, &(d, x.clone()), depth + 1)?);
                    }
                }
                Some(out)
            }
            E::Field { base, .. } | E::Index { base, .. } => {
                let of = self.known(r, &(d, (**base).clone()), depth + 1)?;
                let ids = self.ids(r, at, 0);
                Some(if ids.is_empty() { of } else { ids })
            }
            E::Call {
                callee: Callee::Indirect(f),
                args,
            } => {
                let named = r.named.get(&f.span).is_none_or(Vec::is_empty);
                let closures = r.closures.get(&f.span).filter(|_| named)?;
                let mut out = vec![];
                for n in closures {
                    let params = r.params.get(n).map_or(&[][..], Vec::as_slice);
                    for x in r.results.get(n)?.iter() {
                        let given = match plain(x).kind {
                            E::Local(l, _) => params.iter().position(|p| *p == l),
                            _ => None,
                        };
                        let x = match given {
                            Some(i) => (d, args.get(i)?.clone()),
                            None => (*n, x.clone()),
                        };
                        out.extend(self.known(r, &x, depth + 1)?);
                    }
                }
                Some(out)
            }
            E::Match { arms, .. } => {
                let mut of = (arms.iter())
                    .filter(|a| !matches!(a.pat.kind, PatKind::Wildcard | PatKind::None));
                match (of.next(), of.next()) {
                    (Some(a), None) => self.known(r, &(d, a.body.clone()), depth + 1),
                    _ => None,
                }
            }
            E::Call { callee, args } => {
                // (A new object of the program's function, or an element told by its index or key.)
                // (Not one that gives an object under two names.)
                let made = !self.twice.contains(&e.span)
                    && matches!(callee, Callee::Def(g, _)
                        if r.sums.get(g).is_some_and(|s| s.returned() == 0));
                if self.at.contains_key(&e.span) {
                    self.known(r, &(d, args.first()?.clone()), depth + 1)?;
                    return Some(self.ids(r, at, 0));
                }
                if self.elements.contains(&e.span) {
                    return self.an_element(r, &(d, args.first()?.clone()), e.span, depth);
                }
                made.then(|| vec![whole(Root::Call(e.span))])
            }
            E::Block(b) => {
                let v = b.value.as_deref()?;
                self.known(r, &(d, v.clone()), depth + 1)
            }
            _ => None,
        }
    }
}
