//! Is what a store puts outside surely the object that went into the locked value, or a whole that holds it? One
//! variable or one list may stand for several objects (`const l = [mk(2), mk(3)]; s.jobs.push(l[0]); out.push(l[1]);`),
//! and a copy of another one would miss what the callback changes in it afterwards. So a copy is made only where the
//! same object is told by its name (a variable never given another value, another name of it), its path in one
//! (`h.it`, `l[0]`, with nothing changed there between), the whole that was put together with it, or the call that
//! gave it; and where the store into the value runs whenever the other one does.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::super::both::Ways;
use super::super::regions::{Key, Regions};
use super::unshared;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Lit, PatKind, TyId};

mod apart;
mod origins;

/// So many names and calls of one another are followed.
const MAX_DEPTH: u32 = 6;

/// A part of an object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Field(u32),
    Index(u128),
    /// Each element, in the loop there.
    Each(Span),
    /// Any part of what a call gives that gives one object only.
    One,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Root {
    Local(Key),
    Call(Span),
}

/// An object by its path, as `read` tells it.
#[derive(Clone, Debug)]
struct Id {
    root: Root,
    path: Vec<Step>,
    read: (DefId, Span),
    /// Where it was thrown, if a `catch` variable gave it.
    thrown: Option<(DefId, Span)>,
    /// A variable of a closure whose call gave the object: that one of this call.
    inner: bool,
}

/// An expression in a body.
pub(in super::super) type At = (DefId, Expr);

/// A store or a call that puts something somewhere; `whole`: the value itself, and not some part of it.
#[derive(Clone)]
pub(in super::super) struct Went {
    pub value: At,
    pub whole: bool,
}

/// What the bodies of a callback say of their objects.
#[derive(Default)]
pub(in super::super) struct Origins {
    inits: FxHashMap<Key, At>,
    parts: FxHashMap<Key, (At, Vec<Step>)>,
    assigned: FxHashSet<Key>,
    /// Where a part of some object may be given another value: a call but for a few known ones, and an assignment of
    /// what isn't a plain value to a field or an element.
    writes: Vec<(DefId, Span)>,
    /// Where the elements of some list may move, and the calls that may give one object under two names.
    moves: Vec<(DefId, Span)>,
    twice: FxHashSet<Span>,
    /// The calls that give some element of their receiver (`xs.find(..)`, `xs.pop()`).
    elements: FxHashSet<Span>,
    /// The closures that a method of a list is given, which gets each element of it in turn (`xs.forEach((x) => ..)`).
    turns: FxHashMap<DefId, (At, Span)>,
    /// The types of plain values among what literals are made of.
    plain: FxHashSet<TyId>,
    /// The calls that give an object they made and put into what they were given.
    gives: FxHashSet<Span>,
    /// What is pushed or set into a variable's container.
    puts: FxHashMap<Key, Vec<At>>,
    /// What is put into a part of a variable's object (`h.list.push(x)`).
    inside: FxHashMap<Key, Vec<At>>,
    /// The calls of each closure, with the arguments.
    calls: FxHashMap<DefId, Vec<(DefId, Span, Vec<Expr>)>>,
    /// What a `catch` variable holds, where one thing is thrown.
    thrown: FxHashMap<Key, At>,
    /// Where the `try` block ends that threw it.
    caught: FxHashMap<Span, (DefId, Span)>,
    /// The calls that give one object only, under two names.
    ones: FxHashSet<Span>,
    /// The calls `xs.at(0)` and `by.get(1)`, with the index or the key.
    at: FxHashMap<Span, u128>,
    /// The arguments that what each `new` makes holds.
    held: FxHashMap<Span, Vec<usize>>,
    ways: FxHashMap<DefId, Ways>,
}

impl Origins {
    /// Does `out`, stored outside at its place, surely share with one of `ins`?
    pub(super) fn shares(&self, r: &Regions, ins: &[Went], out: &At) -> bool {
        self.each_call(r, out, 0, &mut |out| {
            ins.iter().any(|i| self.one_shares(r, i, out))
        })
    }

    /// Does `value`, stored into the locked value, surely hold what one of `lefts` put outside of it as it is: the
    /// object that one got, or a list of it as a whole?
    pub(super) fn holds_left(&self, r: &Regions, lefts: &[Went], value: &At) -> bool {
        let of = self.ids(r, value, 0);
        lefts.iter().any(|left| {
            let (d, at) = (left.value.0, left.value.1.span);
            let given = of.iter().any(|i| {
                matches!(i.root, Root::Call(c) if within(at, c) && self.gives.contains(&c))
                    && i.path.is_empty()
            });
            let from = self.ids(r, &left.value, 0);
            let whole = |i: &Id| {
                // (The call that put it outside isn't one between.)
                if !i.path.is_empty() && self.written(self.past(&left.value), i.read) {
                    return false;
                }
                let steps = i.path.iter();
                let all = steps
                    .clone()
                    .all(|s| matches!(s, Step::Field(_) | Step::Each(_)));
                let loops: Vec<Span> = steps.filter_map(each).collect();
                let of_it = from.iter().any(|l| {
                    l.root == i.root && !l.inner && !i.inner && i.path.starts_with(&l.path)
                });
                all && of_it && self.leads(r, (d, at), (value.0, value.1.span), &loops)
            };
            given || of.iter().any(whole) || self.holds(r, value, &from)
        })
    }

    /// Does `is` hold for what `out` is, where that is a parameter of a closure for each of its calls?
    fn each_call(
        &self,
        r: &Regions,
        out: &At,
        depth: u32,
        is: &mut dyn FnMut(&At) -> bool,
    ) -> bool {
        let E::Local(l, _) = plain(&out.1).kind else {
            return is(out);
        };
        let k = r.key((out.0, l));
        let Some(n) = r
            .params
            .get(&k.0)
            .and_then(|ps| ps.iter().position(|p| *p == k.1))
        else {
            return is(out);
        };
        let Some(calls) = self.calls.get(&k.0).filter(|_| depth < MAX_DEPTH) else {
            return is(out);
        };
        is(out)
            || calls.iter().all(|(d, _, args)| {
                let given = args.get(n).map(|a| (*d, a.clone()));
                given.is_some_and(|a| self.each_call(r, &a, depth + 1, is))
            })
    }

    fn one_shares(&self, r: &Regions, went: &Went, out: &At) -> bool {
        self.stored_as(r, &went.value, 0)
            .into_iter()
            .any(|(value, site)| {
                let ins = self.ids(r, &value, 0);
                let outs = self.ids(r, out, 0);
                let met = ins.iter().any(|i| {
                    outs.iter().any(|o| {
                        let Some(loops) = self.same(i, o, went.whole) else {
                            return false;
                        };
                        match o.inner {
                            true => self.always(site),
                            false => {
                                let at = o.thrown.unwrap_or((out.0, out.1.span));
                                self.leads(r, site, at, &loops)
                            }
                        }
                    })
                });
                // One in the other, or both put together with one object.
                let held = || {
                    if !went.whole || !self.leads(r, site, (out.0, out.1.span), &[]) {
                        return false;
                    }
                    let (mut a, mut b) = (ins.clone(), outs.clone());
                    self.held_in(r, &value, 0, &mut a);
                    self.held_in(r, out, 0, &mut b);
                    let meets = |x: &Id, y: &Id| {
                        x.root == y.root && !y.inner && self.same(x, y, true).is_some()
                    };
                    a.iter().any(|x| b.iter().any(|y| meets(x, y)))
                };
                met || held()
            })
    }

    /// The stores that the store of `value` is: of a closure's parameter, one at each call of the closure. Each with
    /// where it is made.
    fn stored_as(&self, r: &Regions, value: &At, depth: u32) -> Vec<(At, (DefId, Span))> {
        let site = (value.0, value.1.span);
        let mut out = vec![(value.clone(), site)];
        let E::Local(l, _) = plain(&value.1).kind else {
            return out;
        };
        let k = r.key((value.0, l));
        let n = r
            .params
            .get(&k.0)
            .and_then(|ps| ps.iter().position(|p| *p == k.1));
        if let (Some(n), true) = (n, depth < MAX_DEPTH && self.always(site)) {
            for (d, at, args) in self.calls.get(&k.0).into_iter().flatten() {
                if let Some(a) = args.get(n) {
                    let more = self.stored_as(r, &(*d, a.clone()), depth + 1);
                    out.extend(more.into_iter().map(|(v, s)| {
                        let here = s == (*d, a.span);
                        (v, if here { (*d, *at) } else { s })
                    }));
                }
            }
        }
        out
    }

    /// Are `i`, which went into the value, and `o` the same object, or one a part of the other? The loops in which
    /// each element of a list went in.
    fn same(&self, i: &Id, o: &Id, whole: bool) -> Option<Vec<Span>> {
        if i.root != o.root || i.inner {
            return None;
        }
        // (Of some part of it only what holds all of it is known to share.)
        if !whole && o.path.len() > i.path.len() {
            return None;
        }
        let mut loops = vec![];
        for (a, b) in i.path.iter().zip(&o.path) {
            match (a, b) {
                _ if a == b => {}
                (Step::Each(at), _) => loops.push(*at),
                _ => return None,
            }
        }
        let long = if i.path.len() > o.path.len() { i } else { o };
        (!self.changed(long, i.read, o.read)).then_some(loops)
    }

    /// May the path of `of` lead elsewhere at one of the two places than at the other? So it may where anything between
    /// them can write: the list or the object may have another name.
    fn changed(&self, of: &Id, a: (DefId, Span), b: (DefId, Span)) -> bool {
        !of.path.is_empty() && self.written(a, b)
    }

    /// Where the store that puts `x` somewhere is done.
    fn past(&self, (d, x): &At) -> (DefId, Span) {
        let round = self
            .writes
            .iter()
            .filter(|w| w.0 == *d && within(x.span, w.1));
        let store = round
            .map(|w| w.1)
            .min_by_key(|w| w.hi - w.lo)
            .unwrap_or(x.span);
        let lo = store.hi;
        (*d, Span { lo, ..store })
    }

    fn written(&self, a: (DefId, Span), b: (DefId, Span)) -> bool {
        if a.0 != b.0 {
            return true;
        }
        let (a, b, d) = match a.1.lo <= b.1.lo {
            true => (a.1, b.1, a.0),
            false => (b.1, a.1, a.0),
        };
        let loops = self.ways.get(&d).map_or(&[][..], |w| &w.loops[..]);
        self.writes.iter().filter(|w| w.0 == d).any(|(_, w)| {
            // (What the later one is an argument of runs after it.)
            let between = w.hi > a.lo && w.lo < b.hi && !(within(b, *w) && *w != b);
            let again = |l: &Span| within(*w, *l) && (within(a, *l) || within(b, *l));
            between || loops.iter().any(again)
        })
    }

    /// Is `o` put together with one of the objects `small`: a literal or a `new` given it, a list it was put into?
    fn holds(&self, r: &Regions, o: &At, small: &[Id]) -> bool {
        let mut held = vec![];
        self.held_in(r, o, 0, &mut held);
        held.iter().any(|a| {
            small.iter().any(|b| {
                let same = a.root == b.root && a.path == b.path && !a.inner && !b.inner;
                same && !self.changed(a, a.read, b.read)
            })
        })
    }

    /// The objects that `o` was surely put together with.
    fn held_in(&self, r: &Regions, o: &At, depth: u32, out: &mut Vec<Id>) {
        if depth > MAX_DEPTH {
            return;
        }
        let d = o.0;
        let mut of = |xs: Vec<&Expr>| {
            for x in xs {
                let x = (d, x.clone());
                out.extend(self.ids(r, &x, 0));
                self.held_in(r, &x, depth + 1, out);
            }
        };
        let e = plain(&o.1);
        match &e.kind {
            E::Tuple(xs) | E::ArrayLit(xs) | E::AdtLit { fields: xs, .. } => {
                of(xs.iter().collect());
            }
            E::New { args, .. } => {
                let held = self.held.get(&e.span).map_or(&[][..], Vec::as_slice);
                of(held.iter().filter_map(|i| args.get(*i)).collect());
            }
            E::Block(b) => {
                if let Some(v) = &b.value {
                    self.held_in(r, &(d, (**v).clone()), depth + 1, out);
                }
            }
            E::Local(l, _) => {
                let k = r.key((d, *l));
                if self.assigned.contains(&k) {
                    return;
                }
                let whole = Id {
                    root: Root::Local(k),
                    path: vec![Step::One],
                    read: (d, e.span),
                    thrown: None,
                    inner: false,
                };
                let kept = |x: &At| !self.changed(&whole, self.past(x), (d, e.span));
                if let Some(x) = self.inits.get(&k).filter(|x| kept(x)) {
                    self.held_in(r, x, depth + 1, out);
                }
                let puts = [self.puts.get(&k), self.inside.get(&k)];
                for x in puts.into_iter().flatten().flatten() {
                    // (A spread puts each element in turn.)
                    let ids = self.ids(r, x, 0);
                    let loops: Vec<Span> = ids
                        .iter()
                        .flat_map(|i| i.path.iter().filter_map(each))
                        .collect();
                    let at = (x.0, x.1.span);
                    if x.0 == d && self.leads(r, at, (d, e.span), &loops) && kept(x) {
                        out.extend(ids);
                        self.held_in(r, x, depth + 1, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// What object `e` tells, by each path that leads to it.
    fn ids(&self, r: &Regions, (d, e): &At, depth: u32) -> Vec<Id> {
        let (d, e) = (*d, plain(e));
        if depth > MAX_DEPTH {
            return vec![];
        }
        let id = |root: Root| Id {
            root,
            path: vec![],
            read: (d, e.span),
            thrown: None,
            inner: false,
        };
        let more = |d: DefId, x: &Expr| self.ids(r, &(d, x.clone()), depth + 1);
        match &e.kind {
            E::Local(l, _) => {
                let k = r.key((d, *l));
                if self.assigned.contains(&k) {
                    return vec![];
                }
                let mut out = vec![id(Root::Local(k))];
                if let Some((b, x)) = self.inits.get(&k) {
                    out.extend(more(*b, x));
                }
                if let Some(((b, x), steps)) = self.parts.get(&k) {
                    for i in more(*b, x) {
                        let all = steps.iter().try_fold(vec![i], |ids, s| {
                            let ids: Vec<Id> = ids
                                .into_iter()
                                .flat_map(|i| self.step(r, i, *s, None, depth))
                                .collect();
                            (!ids.is_empty()).then_some(ids)
                        });
                        out.extend(all.into_iter().flatten());
                    }
                }
                out
            }
            E::Field { base, index, .. } => (more(d, base).into_iter())
                .flat_map(|i| self.step(r, i, Step::Field(*index), Some((d, e.span)), depth))
                .collect(),
            E::Index { base, index, .. } => match literal(index) {
                // (Each element in turn, in the loop that `push(...xs)` is.)
                None if matches!(index.kind, E::Local(..)) && index.span == e.span => {
                    let loops = self.ways.get(&d).map_or(&[][..], |w| &w.loops[..]);
                    let round = loops.iter().filter(|l| within(e.span, **l));
                    match round.min_by_key(|l| l.hi - l.lo) {
                        Some(l) => (more(d, base).into_iter())
                            .flat_map(|i| self.step(r, i, Step::Each(*l), Some((d, e.span)), depth))
                            .collect(),
                        None => vec![],
                    }
                }
                Some(n) => (more(d, base).into_iter())
                    .flat_map(|i| self.step(r, i, Step::Index(n), Some((d, e.span)), depth))
                    .collect(),
                None => vec![],
            },
            E::Block(b) => b.value.as_deref().map_or(vec![], |v| more(d, v)),
            // (`x!`, `x?.y`: the arm for something.)
            E::Match { arms, .. } => {
                let mut of = (arms.iter())
                    .filter(|a| !matches!(a.pat.kind, PatKind::Wildcard | PatKind::None));
                match (of.next(), of.next()) {
                    (Some(a), None) => more(d, &a.body),
                    _ => vec![],
                }
            }
            E::Call { callee, args } => {
                let mut out = vec![id(Root::Call(e.span))];
                out.extend(
                    self.kept_by(r, d, e.span, args)
                        .iter()
                        .flat_map(|(b, x)| more(*b, x)),
                );
                if let (Some(n), Some(list)) = (self.at.get(&e.span), args.first()) {
                    let step = Step::Index(*n);
                    let part = |i| self.step(r, i, step, Some((d, e.span)), depth);
                    out.extend(more(d, list).into_iter().flat_map(part));
                }
                if let Callee::Indirect(f) = callee {
                    out.extend(self.given_by(r, d, f, args, depth));
                }
                out
            }
            _ => vec![],
        }
    }

    /// The one value that the map or the weak reference `args[0]` of a method call holds (`q.get(k)`, `w.deref()`).
    fn kept_by(&self, r: &Regions, d: DefId, at: Span, args: &[Expr]) -> Option<At> {
        let E::Local(l, _) = plain(args.first()?).kind else {
            return None;
        };
        let k = r.key((d, l));
        let (b, init) = self.inits.get(&k).filter(|_| !self.assigned.contains(&k))?;
        let init = plain(init);
        let weak = self
            .held
            .contains_key(&init.span)
            .then(|| self.weak(init))
            .flatten();
        match (weak, self.puts.get(&k).map(Vec::as_slice)) {
            (Some(x), None) => Some((*b, x)),
            (None, Some([one])) if args.len() == 2 => {
                let empty = matches!(&init.kind, E::New { args, .. } if args.is_empty());
                let same = !self.written(self.past(one), (d, at));
                (empty && same).then(|| one.clone())
            }
            _ => None,
        }
    }

    /// What `new WeakRef(x)` refers to.
    fn weak(&self, e: &Expr) -> Option<Expr> {
        match &e.kind {
            E::New { args, .. } if args.len() == 1 && self.ones.contains(&e.span) => {
                args.first().cloned()
            }
            _ => None,
        }
    }

    /// What the call of closure `f` with `args` gives.
    fn given_by(&self, r: &Regions, d: DefId, f: &Expr, args: &[Expr], depth: u32) -> Vec<Id> {
        let named = r.named.get(&f.span).is_none_or(Vec::is_empty);
        let (Some([n]), true) = (r.closures.get(&f.span).map(Vec::as_slice), named) else {
            return vec![];
        };
        let Some([x]) = r.results.get(n).map(|xs| &xs[..]) else {
            return vec![];
        };
        let params = r.params.get(n).map_or(&[][..], Vec::as_slice);
        let mut out = vec![];
        for i in self.ids(r, &(*n, x.clone()), depth + 1) {
            match i.root {
                Root::Local(k) if k.0 == *n => match params.iter().position(|p| *p == k.1) {
                    Some(p) if i.path.is_empty() => {
                        let a = args.get(p).map(|a| (d, a.clone()));
                        out.extend(a.iter().flat_map(|a| self.ids(r, a, depth + 1)));
                    }
                    Some(_) => {}
                    None => out.push(Id { inner: true, ..i }),
                },
                Root::Local(_) => out.push(Id {
                    read: (d, f.span),
                    ..i
                }),
                Root::Call(_) => {}
            }
        }
        out
    }

    /// Part `s` of `i`, read at `here` (or where `i` was), and what was put there when it was made.
    fn step(
        &self,
        r: &Regions,
        i: Id,
        s: Step,
        here: Option<(DefId, Span)>,
        depth: u32,
    ) -> Vec<Id> {
        let one = matches!(i.root, Root::Call(c) if self.ones.contains(&c));
        let s = if one && i.path.is_empty() {
            Step::One
        } else {
            s
        };
        let mut out = vec![];
        let (init, thrown) = match i.root {
            Root::Local(k) if i.path.is_empty() && !i.inner => {
                (self.inits.get(&k), self.thrown.get(&k))
            }
            _ => (None, None),
        };
        let mut part = i.clone();
        part.path.push(s);
        part.read = here.unwrap_or(i.read);
        if let Step::Each(round) = s {
            // (Read turn by turn.)
            let (lo, hi) = (part.read.1.lo.min(round.lo), part.read.1.hi.max(round.hi));
            part.read.1 = Span { lo, hi, ..round };
        }
        if let Some((d, x)) = thrown {
            let held = match &plain(x).kind {
                E::New { args, .. } => match self.held.get(&plain(x).span).map(Vec::as_slice) {
                    Some([n]) => args.get(*n).cloned(),
                    _ => None,
                },
                // (What a function was given that throws an error with it.)
                _ => Some(x.clone()),
            };
            let caught = self.caught.get(&x.span).copied().unwrap_or((*d, x.span));
            let held = held.filter(|_| !self.written(caught, part.read));
            if let Some(held) = held {
                let ids = self.ids(r, &(*d, held), depth + 1).into_iter();
                out.extend(ids.map(|i| Id {
                    thrown: Some((*d, x.span)),
                    ..i
                }));
            }
        }
        // An element of a copy (`[...xs]`, which a spread is read from) is one of what was copied.
        if let (Root::Local(k), Step::Each(_), Some((_, x))) = (i.root, s, init) {
            let empty = matches!(&plain(x).kind, E::ArrayLit(xs) if xs.is_empty());
            let put = self.puts.get(&k).map(Vec::as_slice);
            if let (true, Some([one]), false) =
                (empty, put, self.changed(&part, part.read, one_at(put)))
            {
                out.extend(self.ids(r, one, depth + 1));
            }
        }
        if let Some((d, x)) = init {
            let x = plain(x);
            let of = match (&x.kind, s) {
                (E::AdtLit { fields, .. }, Step::Field(n)) => fields.get(n as usize),
                (E::ArrayLit(xs) | E::Tuple(xs), Step::Index(n)) => {
                    usize::try_from(n).ok().and_then(|n| xs.get(n))
                }
                (E::New { args, .. }, Step::Field(_)) => {
                    match self.held.get(&x.span).map(Vec::as_slice) {
                        Some([n]) => args.get(*n),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let (Some(of), false) = (of, self.changed(&part, (*d, x.span), part.read)) {
                out.extend(self.ids(r, &(*d, of.clone()), depth + 1));
            }
        }
        out.push(part);
        out
    }

    /// Does `site` run whenever its body does?
    fn always(&self, (d, at): (DefId, Span)) -> bool {
        self.ways.get(&d).is_some_and(|w| w.always(at))
    }

    /// Does `a` run whenever `b` does, but for the loops `but`? In a closure: at a call of it.
    fn leads(&self, r: &Regions, a: (DefId, Span), b: (DefId, Span), but: &[Span]) -> bool {
        self.leads_at(r, a, b, but, 0)
    }

    fn leads_at(
        &self,
        r: &Regions,
        a: (DefId, Span),
        b: (DefId, Span),
        but: &[Span],
        depth: u32,
    ) -> bool {
        if a.0 == b.0 {
            return self.ways.get(&a.0).is_some_and(|w| w.leads(a.1, b.1, but));
        }
        if depth > MAX_DEPTH {
            return false;
        }
        let calls = |d: DefId| self.calls.get(&d).map_or(&[][..], Vec::as_slice);
        if b.0 != r.callback {
            let of = calls(b.0);
            return !of.is_empty()
                && of
                    .iter()
                    .all(|(d, at, _)| self.leads_at(r, a, (*d, *at), but, depth + 1));
        }
        self.always(a)
            && (calls(a.0).iter()).any(|(d, at, _)| self.leads_at(r, (*d, *at), b, but, depth + 1))
    }
}

/// Where the one thing that was put into a list is.
fn one_at(put: Option<&[At]>) -> (DefId, Span) {
    match put {
        Some([one]) => (one.0, one.1.span),
        _ => (DefId(u32::MAX), Span::DUMMY),
    }
}

fn each(s: &Step) -> Option<Span> {
    match s {
        Step::Each(at) => Some(*at),
        _ => None,
    }
}

fn within(s: Span, o: Span) -> bool {
    o.lo <= s.lo && s.hi <= o.hi
}

/// `e` without the shares and the conversions around it.
pub(super) fn plain(e: &Expr) -> &Expr {
    match &unshared(e).kind {
        E::Upcast(x)
        | E::WrapSome(x)
        | E::UnwrapSome(x, _)
        | E::Downcast(x)
        | E::ToDyn { expr: x, .. } => plain(x),
        _ => unshared(e),
    }
}

fn literal(e: &Expr) -> Option<u128> {
    match &e.kind {
        E::Lit(Lit::Int(n)) => Some(n.get()),
        E::Cast(x) => literal(x),
        E::Lit(Lit::Float(n)) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as u128),
        _ => None,
    }
}

/// The variable that `place` is, or is a part of (`true`).
fn rooted(place: &Expr) -> Option<(crate::hir::LocalId, bool)> {
    let place = plain(place);
    match &place.kind {
        E::Local(l, _) => Some((*l, false)),
        E::Field { base, .. } | E::Index { base, .. } => Some((rooted(base)?.0, true)),
        _ => None,
    }
}
