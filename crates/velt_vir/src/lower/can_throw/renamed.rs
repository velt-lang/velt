//! What can throw after an edit whose bodies have something else than before (again.rs), without solving it
//! again. A body that is checked again makes its closures anew, under other numbers, and most edits come to
//! call something more, or something less: the answers are what they were but for the numbers.
//!
//! The closures that are gone are taken for the ones that came, one for one of the same type. Under those
//! names the answers there were are the least that hold of the edited program if
//!
//! - of each body that threw nothing, nothing it has now throws either, and
//! - each body that throws still has a reason to. One it had before and has yet is one. Where it lost one,
//!   another counts that was found to throw before it was ([`CanThrow::found`]): two that throw because of
//!   each other are no reason.
//!
//! Which closures are taken for which is a guess: a wrong one fails these. Whatever isn't told here is solved.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{Def, DefId, Mentions, Program, TyId, TyTable};

use super::again::Reading;
use super::promises::{callee, Walked};
use super::solve::Node;
use super::traps::trap_types;
use super::types::{alike, fill, Binds};
use super::{may_throw, CanThrow, Made, Source};

/// [`CanThrow::found`] of what no other's answer may rest on.
pub(super) const LAST: u32 = u32::MAX;

/// The closures that came, by those that are gone.
#[derive(Default)]
struct Names {
    to: FxHashMap<DefId, DefId>,
    from: FxHashMap<DefId, DefId>,
}

impl Names {
    fn pair(&mut self, gone: DefId, came: DefId) {
        self.to.insert(gone, came);
        self.from.insert(came, gone);
    }

    fn part(&mut self, gone: DefId) {
        if let Some(came) = self.to.remove(&gone) {
            self.from.remove(&came);
        }
    }

    fn now(&self, d: DefId) -> DefId {
        self.to.get(&d).copied().unwrap_or(d)
    }

    fn before(&self, d: DefId) -> DefId {
        self.from.get(&d).copied().unwrap_or(d)
    }

    fn node(&self, n: Node) -> Node {
        match n {
            Node::Fn(d) => Node::Fn(self.now(d)),
            Node::Body(d) => Node::Body(self.now(d)),
            Node::Steps(d) => Node::Steps(self.now(d)),
            n => n,
        }
    }

    fn source(&self, s: &Source) -> Source {
        match s {
            Source::Fn(d, targs) => Source::Fn(self.now(*d), targs.clone()),
            Source::Body(d) => Source::Body(self.now(*d)),
            Source::Known(d) => Source::Known(self.now(*d)),
            Source::Steps(d, targs) => Source::Steps(self.now(*d), targs.clone()),
            s => s.clone(),
        }
    }

    fn all(&self, of: &FxHashSet<DefId>) -> FxHashSet<DefId> {
        of.iter().map(|&d| self.now(d)).collect()
    }
}

type Sources<'a> = FxHashMap<Node, &'a [Source]>;

fn by_node(of: &[(Node, Vec<Source>)]) -> Sources<'_> {
    of.iter().map(|(n, s)| (*n, &s[..])).collect()
}

/// The closures of a reading that `other` hasn't, each with its type; `None`: only called, by a name.
fn closures(of: &Reading, other: &Reading) -> Vec<(DefId, Option<TyId>)> {
    let valued = |r: &Reading, d| r.closures.binary_search_by_key(&d, |c| c.0).is_ok();
    let values = of.closures.iter().map(|&(d, t)| (d, Some(t)));
    let called = of.by_name.iter().map(|&d| (d, None));
    let mut all: Vec<_> = (values.chain(called))
        .filter(|&(d, _)| !valued(other, d) && !other.by_name.contains(&d))
        .collect();
    all.sort_unstable_by_key(|c| c.0);
    all
}

/// The answers `before` for the edited program `p`, whose bodies have `is` where they had `was`. `shared`: the
/// closures that functions of other files call by a name. `woken`: those that were calm (calm.rs), of which
/// nothing was read before. `None`: not told.
pub(super) fn renamed(
    before: &CanThrow,
    (was, is): (&Reading, &Reading),
    (p, types): (&Program, &mut TyTable),
    (shared, woken): (&FxHashSet<DefId>, &[DefId]),
) -> Option<CanThrow> {
    let (gone, came) = (closures(was, is), closures(is, was));
    // One that is the same number is of the same type.
    let kept = |&(d, t): &(DefId, TyId)| {
        let other = is.closures.binary_search_by_key(&d, |c| c.0);
        other.map_or(true, |i| is.closures[i].1 == t)
    };
    let other = |&(d, _): &(DefId, _)| shared.contains(&d) || before.plain.contains(&d);
    if !was.closures.iter().all(kept) || gone.iter().chain(&came).any(other) {
        return None;
    }
    let (had, have) = (by_node(&was.sources), by_node(&is.sources));
    let mut names = Names::default();
    // First those that have the same, then any.
    for same in [true, false] {
        for &(d, t) in &came {
            if names.from.contains_key(&d) {
                continue;
            }
            let fits = |&&(g, of): &&(DefId, Option<TyId>)| {
                let has = |d, of: &Sources<'_>| of.get(&Node::Fn(d)).map(|s| s.to_vec());
                of == t && !names.to.contains_key(&g) && (!same || has(g, &had) == has(d, &have))
            };
            if let Some(&(g, _)) = gone.iter().find(fits) {
                names.pair(g, d);
            }
        }
    }
    let mut to = Told {
        before,
        p,
        types,
        names,
        woken,
        came: FxHashMap::default(),
    };
    while let Some(d) = to.fails(&had, &have, &came)? {
        to.names.part(d);
        to.came.clear();
    }
    let lone = |of: &[(DefId, Option<TyId>)], known: &FxHashMap<DefId, DefId>| -> Vec<DefId> {
        let lone = of.iter().filter(|(d, _)| !known.contains_key(d));
        lone.map(|&(d, _)| d).collect()
    };
    let gone = lone(&gone, &to.names.to);
    let came = lone(&came, &to.names.from);
    if !to.rest_is_same(was, is, (&gone, &came)) || !to.values_stay(was, is, (&gone, &came)) {
        return None;
    }
    to.answers((was, is), &gone)
}

struct Told<'a> {
    before: &'a CanThrow,
    p: &'a Program,
    types: &'a mut TyTable,
    names: Names,
    /// Those of which nothing had to be read before.
    woken: &'a [DefId],
    /// Do the closures throw that came for none that is gone?
    came: FxHashMap<DefId, bool>,
}

impl Told<'_> {
    /// A closure that is gone and isn't the one it was taken for; `None` where a body that is no such
    /// closure has another answer, or one that isn't told.
    fn fails(
        &mut self,
        had: &Sources<'_>,
        have: &Sources<'_>,
        came: &[(DefId, Option<TyId>)],
    ) -> Option<Option<DefId>> {
        // Those that came for none: what throws in them, through each other too.
        let mut lone: Vec<DefId> = came.iter().map(|c| c.0).collect();
        lone.retain(|d| !self.names.from.contains_key(d));
        self.came.extend(lone.iter().map(|&d| (d, false)));
        loop {
            let mut more = false;
            for &d in &lone {
                let has = have.get(&Node::Fn(d)).copied().unwrap_or_default();
                if has.iter().any(|s| self.is_open(s)) {
                    return None;
                }
                if !self.came[&d] && has.iter().any(|s| self.throws(s) == Some(true)) {
                    self.came.insert(d, true);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        for d in lone {
            let has = have.get(&Node::Fn(d)).copied().unwrap_or_default();
            if !self.came[&d] && has.iter().any(|s| self.throws(s).is_none()) {
                return None;
            }
        }
        for (&n, had) in had {
            let had: Vec<Source> = had.iter().map(|s| self.names.source(s)).collect();
            let now = self.names.node(n);
            let Some(have) = have.get(&now) else {
                // (One that is gone for good. A function has a list, if an empty one.)
                match n {
                    Node::Fn(d) if matches!(self.p.def(d), Def::Absent) => continue,
                    _ => return None,
                }
            };
            if self.stays(n, &had, have) {
                continue;
            }
            match n {
                Node::Fn(d) if d != self.names.now(d) => return Some(Some(d)),
                _ => return None,
            }
        }
        for (&n, have) in have {
            let was = match n {
                Node::Fn(d) if self.came.contains_key(&d) => continue,
                Node::Fn(d) => Node::Fn(self.names.before(d)),
                Node::Body(d) => Node::Body(self.names.before(d)),
                Node::Steps(d) => Node::Steps(self.names.before(d)),
                n => n,
            };
            // One that was calm wasn't read, and had nothing that throws.
            let calm = |d: DefId| self.before.calm.get(d.0 as usize) == Some(&true);
            let calm = matches!(was, Node::Fn(d) if calm(d));
            if !had.contains_key(&was) && !(calm && self.stays(was, &[], have)) {
                return None;
            }
        }
        Some(None)
    }

    /// Is the answer of `n`, which had `had` (under the names of now) and has `have`, what it was?
    fn stays(&mut self, n: Node, had: &[Source], have: &[Source]) -> bool {
        let lost: Vec<&Source> = had.iter().filter(|s| !have.contains(s)).collect();
        let more: Vec<&Source> = have.iter().filter(|s| !had.contains(s)).collect();
        if lost.is_empty() && more.is_empty() {
            return true;
        }
        let Node::Fn(d) = n else { return false };
        if self.before.plain.contains(&d) || lost.iter().chain(&more).any(|s| self.is_open(s)) {
            return false;
        }
        if !self.before.throws(d) {
            return more.iter().all(|s| self.throws(s) == Some(false));
        }
        lost.iter().all(|s| self.throws(s) == Some(false)) || {
            let since = self.found(d);
            have.iter().any(|s| match s {
                Source::Always => true,
                Source::Known(d) => self.found(self.names.before(*d)) < since,
                Source::Fn(d, _) => self.is_plain_call(*d) && self.found(*d) < since,
                _ => false,
            })
        }
    }

    /// When `d` of the program before was found to throw.
    fn found(&self, d: DefId) -> u32 {
        self.before.found.get(d.0 as usize).copied().unwrap_or(LAST)
    }

    /// Does a call of `d` throw as `d` does: is it no closure, and no generated function (generated.rs)?
    fn is_plain_call(&self, d: DefId) -> bool {
        let known = (d.0 as usize) < self.before.fns.len();
        known
            && !self.before.closures.contains_key(&d)
            && !self.names.from.contains_key(&d)
            && !self.came.contains_key(&d)
            && !self.p.generated.keys().any(|(of, _)| *of == d)
    }

    /// Does `s` say something of the type parameters of the body it is in, which others ask for?
    fn is_open(&self, s: &Source) -> bool {
        let open = |t: &TyId| self.types.may_mention(*t, Mentions::PARAM);
        match s {
            Source::Fn(d, targs) => {
                let own = self.before.closures.get(d);
                targs.iter().any(open) || own.is_some_and(open)
            }
            Source::Steps(_, targs) | Source::Inits(_, Some(targs)) => targs.iter().any(open),
            Source::Known(d) => self.before.by.contains_key(&self.names.before(*d)),
            Source::Inits(_, None) => true,
            Source::Promise(t)
            | Source::Value(t)
            | Source::Viewed(t)
            | Source::TextOf(t)
            | Source::Refused(t) => open(t),
            Source::Always
            | Source::Body(_)
            | Source::Getter
            | Source::View
            | Source::Text
            | Source::Slot(..) => false,
        }
    }

    /// Does `s`, which isn't open, throw by the answers before? `None`: not told.
    fn throws(&mut self, s: &Source) -> Option<bool> {
        match s {
            Source::Always => Some(true),
            Source::Known(d) => match self.came.get(d) {
                Some(&yes) => Some(yes),
                None if self.before.plain.contains(d) => None,
                None => Some(self.before.throws(self.names.before(*d))),
            },
            Source::Fn(d, targs) => {
                if !self.is_plain_call(*d) || self.before.plain.contains(d) {
                    return None;
                }
                if self.before.throws(*d) {
                    return Some(true);
                }
                let binds: Binds = targs.iter().map(|&t| Some(t)).collect();
                let by = self.before.by.get(d).cloned().unwrap_or_default();
                Some(by.into_iter().any(|t| {
                    let t = fill(self.types, t, &binds);
                    self.value_throws(t)
                }))
            }
            Source::Value(t) => {
                let t = fill(self.types, *t, &vec![]);
                Some(self.value_throws(t))
            }
            Source::Slot(d, s) => Some(self.before.slots.contains(&(*d, *s))),
            Source::Text => Some(self.before.texts),
            _ => None,
        }
    }

    fn value_throws(&mut self, t: TyId) -> bool {
        may_throw(self.types, t) && self.before.value(self.p, self.types, t)
    }

    /// Is all else the bodies have what it was, but for the closures `gone` and `came`, taken for none?
    fn rest_is_same(
        &self,
        was: &Reading,
        is: &Reading,
        (gone, came): (&[DefId], &[DefId]),
    ) -> bool {
        let names = &self.names;
        let mut by_name = names.all(&was.by_name);
        by_name.retain(|d| !gone.contains(d));
        by_name.extend(came.iter().filter(|d| is.by_name.contains(d)));
        let generated = |r: &Reading, now: &dyn Fn(DefId) -> DefId| -> FxHashSet<(TyId, DefId)> {
            r.generated.iter().map(|&(t, d)| (t, now(d))).collect()
        };
        self.promises_stay(was, is, (gone, came))
            && generated(was, &|d| names.now(d)) == generated(is, &|d| d)
            && names.all(&was.fixed) == is.fixed
            && names.all(&was.plain) == is.plain
            && by_name == is.by_name
            && was.raw == is.raw
            && was.makes == is.makes
            && was.says == is.says
            && was.views == is.views
            && was.never_proxies == is.never_proxies
            && was.loose_eq == is.loose_eq
            && was.makers == is.makers
    }

    /// Do the bodies make the promises they made: what is called more or less makes none, whoever that calls?
    fn promises_stay(
        &self,
        was: &Reading,
        is: &Reading,
        (gone, came): (&[DefId], &[DefId]),
    ) -> bool {
        let names = &self.names;
        // `s` is under the names of now.
        let makes_none = |s: &Source| {
            let (Some(promising), Some((n, _))) = (&self.before.promising, callee(s)) else {
                return true;
            };
            match n {
                Node::Fn(d) if came.contains(&d) => true,
                Node::Fn(d) => {
                    let d = names.before(d);
                    (d.0 as usize) < self.before.fns.len() && !promising.contains(&Node::Fn(d))
                }
                n => !promising.contains(&n),
            }
        };
        let lone = |n: Node, of: &[DefId]| matches!(n, Node::Fn(d) if of.contains(&d));
        let silent = |w: &Walked| w.makes_none() && w.calls.iter().all(makes_none);
        let mut now: FxHashMap<Node, &Walked> = is.walked.iter().map(|(n, w)| (*n, w)).collect();
        let stay = was.walked.iter().all(|(n, w)| {
            if lone(*n, gone) {
                return silent(w);
            }
            let Some(now) = now.remove(&names.node(*n)) else {
                return false;
            };
            let calls: FxHashSet<Source> = w.calls.iter().map(|s| names.source(s)).collect();
            calls.symmetric_difference(&now.calls).all(makes_none)
                && w.same_but_calls(now, |d| names.now(d))
        });
        // (One that was calm made none.)
        let new = |n: Node| lone(n, came) || lone(n, self.woken);
        stay && { now }.iter().all(|(n, w)| new(*n) && silent(w))
    }

    /// Do the values of each function type throw as before, with the functions the bodies make values now?
    fn values_stay(
        &mut self,
        was: &Reading,
        is: &Reading,
        (gone, came): (&[DefId], &[DefId]),
    ) -> bool {
        type Value = (TyId, DefId, Option<Vec<TyId>>);
        let had: FxHashSet<Value> = (was.made.iter())
            .map(|(t, d, targs)| (*t, self.names.now(*d), targs.clone()))
            .collect();
        let have: FxHashSet<Value> = is.made.iter().cloned().collect();
        let lost = had.difference(&have).all(|(t, d, _)| {
            let since = self.found(*d);
            // Another of that type that was found to throw before it.
            let other = |m: &Made| {
                let its = !m.generator && m.throws && m.ty == *t && !gone.contains(&m.of);
                its && self.found(m.of) < since
            };
            gone.contains(d)
                && !self.before.by.contains_key(d)
                && (!self.before.throws(*d) || self.before.made.iter().any(other))
        });
        // A handler may have any function of a trap's type, whether it throws or not (`Solver::has_trap`).
        let [_, _, proxies] = is.says;
        if proxies && had != have {
            let Some(traps) = trap_types(self.p, self.types, &[]) else {
                return false;
            };
            let trap =
                |t: TyId| (traps.iter()).any(|&a| alike(self.p, self.types, t, a, &mut vec![]));
            if had.symmetric_difference(&have).any(|&(t, ..)| trap(t)) {
                return false;
            }
        }
        let values = self.before.values.borrow();
        let quiet = |t: TyId| {
            let asked = values.iter().filter(|(_, yes)| !**yes);
            { asked }.all(|(&of, _)| !alike(self.p, self.types, t, of, &mut vec![]))
        };
        let more = have.difference(&had);
        lost && { more }.all(|(t, d, _)| came.contains(d) && (!self.came[d] || quiet(*t)))
    }

    /// The answers before, under the names of now.
    fn answers(self, (was, is): (&Reading, &Reading), gone: &[DefId]) -> Option<CanThrow> {
        let (before, names) = (self.before, &self.names);
        let count = self.p.defs.len();
        // Nothing was read of a function that is new and none of these closures.
        let told = |i: usize| {
            let d = DefId(i as u32);
            let named = names.from.contains_key(&d) || self.came.contains_key(&d);
            named || !matches!(self.p.defs[i], Def::Fn(_))
        };
        if !(before.fns.len()..count).all(told) || before.fns.len() > count {
            return None;
        }
        let mut c = before.clone();
        c.fns.resize(count, false);
        c.found.resize(count, LAST);
        // (A function that is no closure and is gone had its answer too.)
        let functions = was.sources.iter().filter_map(|(n, _)| match n {
            Node::Fn(d) if matches!(self.p.def(*d), Def::Absent) => Some(d),
            _ => None,
        });
        let ends = names.to.keys().chain(gone).chain(functions);
        for d in ends {
            c.fns[d.0 as usize] = false;
            c.found[d.0 as usize] = LAST;
            c.closures.remove(d);
            c.by.remove(d);
            if let Some(calm) = c.calm.get_mut(d.0 as usize) {
                *calm = false;
            }
        }
        for (d, now) in &names.to {
            c.fns[now.0 as usize] = before.throws(*d);
            c.found[now.0 as usize] = self.found(*d);
            if let Some(by) = before.by.get(d) {
                c.by.insert(*now, by.clone());
            }
        }
        for (d, yes) in &self.came {
            c.fns[d.0 as usize] = *yes;
        }
        for d in (names.from.keys().chain(self.came.keys())).chain(self.woken) {
            if let Some(calm) = c.calm.get_mut(d.0 as usize) {
                *calm = false;
            }
        }
        c.closures.extend(is.closures.iter().copied());
        c.bodies = names.all(&before.bodies);
        c.plain = names.all(&before.plain);
        c.promising =
            (before.promising.as_ref()).map(|p| p.iter().map(|&n| names.node(n)).collect());
        c.by_name = names.all(&before.by_name);
        c.by_name.retain(|d| !gone.contains(d));
        c.by_name.extend(&is.by_name);
        c.made.retain(|m| !gone.contains(&m.of));
        for m in &mut c.made {
            m.of = names.now(m.of);
        }
        let more = is
            .made
            .iter()
            .filter(|(_, d, _)| self.came.get(d) == Some(&true));
        c.made.extend(more.map(|(ty, of, _)| Made {
            ty: *ty,
            of: *of,
            generator: false,
            throws: true,
            by: vec![],
        }));
        Some(c)
    }
}
