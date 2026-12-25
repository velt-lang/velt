//! Per-function summaries for the `with` checks (super module docs): which parameters a
//! function may store a part of into which other parameters (`addTo(xs) { xs.push(this.inner) }`
//! stores from `this` into `xs`), and from which parameters it may make a promise (`fire(o) {
//! const p = bump(o); }`). A call in a callback then crosses the lock only where its callee's
//! summary says so.
//!
//! A summary is a fixpoint over the program's functions (a callee's summary feeds its callers').
//! Inside a body each local reaches a set of the function's parameters, like the regions of a
//! callback (`super::regions`): bound to an expression, it reaches what the expression mentions;
//! a fresh local reaches what is stored into it. A store into a place reaching parameter `j` of
//! a value reaching parameter `i` is a flow `i → j`. Calls follow their callee's summary; a call
//! whose callee is not known (a function value, a virtual or interface method, an extern, an
//! intrinsic) may store any argument into any argument it may modify, and a function value it
//! calls may keep its arguments. Copy values and strings never flow.

use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::rc::Rc;

use velt_common::Span;

use super::dispatch::{dispatched, Dispatch};
use super::facts::Asked;
use super::gives::{thrown, Sums};
use super::links::{given, link_of, sources, Followed, Link, Links};
use super::of_unit::Holding;
use super::regions::{pat_locals, reach, Facts, TypeFacts};
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::defs::{BodyState, FnKind};
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, Stmt, StmtKind as S,
    TyId, UseMode,
};
use crate::visit_ref::{self as visit, Visit};

/// What a call of a function may do with its arguments (indices of `FnDef::params`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    /// `(i, j)`: a part of argument `i` may be stored into argument `j`.
    pub(super) flows: BTreeSet<(usize, usize)>,
    /// Arguments a promise the call makes (and may leave running) may use.
    pub(super) promises: u64,
    /// Arguments the result may hold a part of, as the body returns it ([`Summary::returned`]).
    returns: u64,
}

impl Summary {
    /// The arguments the result may hold a part of: those it may be a part of, and what the call
    /// stores into those (`return this.add(x)`).
    pub(super) fn returned(&self) -> u64 {
        let mut out = self.returns;
        loop {
            let into = |j: usize| out & bit(j) != 0;
            let more = (self.flows.iter().filter(|f| into(f.1))).fold(out, |b, f| b | bit(f.0));
            if more == out {
                return out;
            }
            out = more;
        }
    }
}

/// The summaries of the program's functions (not of closures, which are called as values, but
/// for an object literal's functions a dispatched call may run).
pub(super) struct Summaries {
    pub(super) sums: Rc<Sums>,
    /// The variables each closure made in a summarized body captures (in that body).
    captures: FxHashMap<DefId, Vec<LocalId>>,
    /// Object types with a field assigned somewhere (`Program::assigned_objects`, known only once
    /// sema is done): a copy of such a value can drift from the original.
    pub(super) assigned: FxHashSet<DefId>,
    /// The methods each dispatched call may run (`super::dispatch`).
    pub(super) dispatch: Dispatch,
    /// The functions summarized when restricted (`compute`'s `asked` and their callees).
    wanted: Option<FxHashSet<DefId>>,
}

impl Summaries {
    /// `asked`: the functions whose summaries the checks may read, or `None` for all of them.
    /// Only those, the functions they call by name and those their dispatched calls may run
    /// (`Dispatch::reach`), directly or not, are summarized: a
    /// summary depends only on its callees' (`Walk::callees`), and the passes visit them in the
    /// same order as among all functions, so each comes out as it would among all of them.
    ///
    /// Of a finished unit's functions, those whose summary no program changes come with the unit
    /// (`super::of_unit`).
    pub(super) fn compute(cx: &mut Ctx, asked: Option<FxHashSet<DefId>>) -> Self {
        let kept = asked.as_ref().map(|_| Holding::find(cx));
        let check = (asked.clone()).filter(|_| crate::body::lazy_std::kept_check());
        let s = Self::compute_with(cx, asked, &kept.unwrap_or_default());
        if let Some(asked) = check {
            let whole = Self::compute_with(cx, Some(asked), &Holding::default());
            super::of_unit::check(cx, &s, &whole);
        }
        s
    }

    fn compute_with(cx: &mut Ctx, asked: Option<FxHashSet<DefId>>, kept: &Holding) -> Self {
        let (wanted, dispatch) = Dispatch::reach(cx, asked, kept);
        let sums: Sums = (wanted.iter().flatten())
            .filter_map(|&d| Some((d, kept.get(cx, d)?.clone())))
            .collect();
        let fns: Vec<DefId> = cx
            .fn_defs
            .iter()
            .copied()
            .filter(|d| wanted.as_ref().is_none_or(|w| w.contains(d)) && !sums.contains_key(d))
            .filter(|d| {
                let info = cx.fn_info(*d);
                info.state == BodyState::Done
                    && (info.kind != FnKind::Closure
                        || dispatch.runs_closure(*d)
                        || !cx.scopes[info.module].is_std)
            })
            .collect();
        let captures = (dispatch.made.iter())
            .filter_map(|&c| match cx.defs.get(c.0 as usize) {
                Some(Some(Def::Fn(f))) if !f.captures.is_empty() => {
                    Some((c, f.captures.iter().map(|k| k.outer).collect()))
                }
                _ => None,
            })
            .collect();
        let mut s = Summaries {
            sums: Rc::new(sums),
            captures,
            assigned: crate::assigned_fields::assigned_objects(cx),
            dispatch,
            wanted,
        };
        // A body's summary depends only on the summaries of the functions it calls by name
        // (`Walk::callees`). A pass summarizes a function again only when one of those changed
        // after its last summary (otherwise the result is the one it already has), so each pass
        // after the first walks only the callers of what the previous one changed.
        let mut callees: FxHashMap<DefId, FxHashSet<DefId>> = FxHashMap::default();
        // The run (a counter over every `summarize`) that last summarized a function, and the
        // run that last changed its summary.
        let mut last_run: FxHashMap<DefId, u64> = FxHashMap::default();
        let mut changed_at: FxHashMap<DefId, u64> = FxHashMap::default();
        let mut run = 0u64;
        // A finished unit's bodies (std's, in a check by units) are read in place, never taken
        // out: the facts about their types are learned first. Other bodies are taken out while
        // the walk asks `Ctx`.
        let mut learned = TypeFacts::new(cx);
        for &d in &fns {
            if cx.is_frozen(d) {
                learned.learn(cx, &s.dispatch, d);
            }
        }
        // Passes repeat until one changes no summary. A summary is bounded by the parameter pairs
        // and bits, and grows with its callees' summaries; it is not monotone across passes,
        // though: one computed while a callee had no summary yet (read as an unknown callee,
        // which may store any argument into any argument it modifies) can shrink once that
        // callee has its own. Functions that call each other in a cycle can also take turns
        // (one gains a flow as another loses it, #3857's walks through `A | null` and
        // `B | null`), so a summary that has changed `SETTLE` times only grows from then on: it
        // keeps what it had (a flow more is a check more), and the passes end. The pass order
        // is fixed, so the result does not depend on hashing.
        const SETTLE: u32 = 8;
        let mut changes: FxHashMap<DefId, u32> = FxHashMap::default();
        loop {
            let mut changed = false;
            for &d in &fns {
                if let (Some(&at), Some(cs)) = (last_run.get(&d), callees.get(&d)) {
                    if cs.iter().all(|g| changed_at.get(g).is_none_or(|&c| c < at)) {
                        continue;
                    }
                }
                let i = d.0 as usize;
                let (mut new, cs) = if cx.is_frozen(d) {
                    let Some(Def::Fn(f)) = cx.defs.get(i).and_then(|x| x.as_ref()) else {
                        continue;
                    };
                    run += 1;
                    summarize(&mut learned, &s, d, f)
                } else {
                    let Some(Def::Fn(f)) = cx.defs[i].take() else {
                        continue;
                    };
                    run += 1;
                    let known = &mut learned;
                    let r = summarize(&mut Asked { cx, known }, &s, d, &f);
                    cx.defs[i] = Some(Def::Fn(f));
                    r
                };
                last_run.insert(d, run);
                callees.insert(d, cs);
                let n = changes.entry(d).or_insert(0);
                if *n >= SETTLE {
                    if let Some(old) = s.sums.get(&d) {
                        new.flows.extend(old.flows.iter().copied());
                        new.promises |= old.promises;
                        new.returns |= old.returns;
                    }
                }
                if s.sums.get(&d) != Some(&new) {
                    *n += 1;
                    Rc::make_mut(&mut s.sums).insert(d, new);
                    changed_at.insert(d, run);
                    changed = true;
                }
            }
            if !changed {
                return s;
            }
        }
    }

    pub(super) fn get(&self, d: DefId) -> Option<&Summary> {
        // A summary read outside the restricted set would read `None` and lose its errors.
        debug_assert!(
            self.wanted.as_ref().is_none_or(|w| w.contains(&d)),
            "ICE: the `with` checks read a summary they did not ask for"
        );
        self.sums.get(&d)
    }

    /// The arguments (indices into the call's) a promise of the call at `span` of `callee` may
    /// use: its callee's summary, or the union of the summaries of the methods a dispatched call
    /// may run.
    pub(super) fn promised(&self, callee: &Callee, span: Span) -> u64 {
        match callee {
            Callee::Def(g, _) => self.get(*g).map_or(0, |s| s.promises),
            _ if dispatched(callee) => {
                let mut out = 0;
                for &t in self.dispatch.targets(span) {
                    let Some(s) = self.get(t.0) else { continue };
                    let args = bits_of(s.promises).filter_map(|p| self.dispatch.arg_of(t, p));
                    out |= args.fold(0, |b, a| b | bit(a));
                }
                out
            }
            _ => 0,
        }
    }

    /// The arguments (indices among the `n` of the `new` at `span`) the object it makes holds:
    /// those its constructor stores into `this`, directly or through another argument stored
    /// there; every one when the constructor has no summary (yet), as an unknown callee may.
    pub(super) fn held(&self, span: Span, n: usize) -> Vec<usize> {
        let Some((c, this)) = self.dispatch.ctor(span) else {
            return vec![];
        };
        let Some(sum) = self.get(c) else {
            return (0..n).collect();
        };
        let mut into: u64 = (0..this).fold(0, |b, p| b | bit(p));
        loop {
            let more = sum
                .flows
                .iter()
                .filter(|&&(_, q)| into & bit(q) != 0)
                .fold(into, |b, &(p, _)| b | bit(p));
            if more == into {
                break;
            }
            into = more;
        }
        bits_of(into)
            .filter_map(|p| p.checked_sub(this))
            .filter(|&a| a < n)
            .collect()
    }

    /// The variables closure `n`, made in a summarized body, captures.
    pub(super) fn captured(&self, n: DefId) -> Vec<LocalId> {
        self.captures.get(&n).cloned().unwrap_or_default()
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

/// The parameter bit of the parameter at `i` (parameters past 63 share the last bit).
pub(super) fn bit(i: usize) -> u64 {
    1 << i.min(63)
}

pub(super) fn bits_of(b: u64) -> impl Iterator<Item = usize> {
    let mut left = b;
    std::iter::from_fn(move || {
        let i = (left != 0).then(|| left.trailing_zeros() as usize)?;
        left &= left - 1;
        Some(i)
    })
}

/// Summary of body `f` of `d` given its callees' current summaries, and the functions whose
/// summaries it read (the callees it calls by name).
fn summarize<F: Facts + ?Sized>(
    facts: &mut F,
    s: &Summaries,
    d: DefId,
    f: &FnDef,
) -> (Summary, FxHashSet<DefId>) {
    let mut w = Walk {
        facts,
        s,
        bits: FxHashMap::default(),
        alias: FxHashMap::default(),
        links: Links::default(),
        followed: Followed::default(),
        names_fns: s.dispatch.names_fns(d),
        out: Summary::default(),
        changed: false,
        spawned: FxHashSet::default(),
        callees: FxHashSet::default(),
    };
    for (i, p) in f.params.iter().enumerate() {
        w.bits.insert(p.local, bit(i));
        w.alias.insert(p.local, bit(i));
    }
    loop {
        w.changed = false;
        visit::block(&f.body.block, &mut w);
        if let Some(v) = &f.body.block.value {
            w.returned(v);
        }
        // A promise, or a generator, holds what its body may still use.
        if f.is_async || f.is_generator {
            w.out.returns = u64::MAX;
        }
        if !w.changed {
            return (w.out, w.callees);
        }
    }
}

struct Walk<'a, 's, F: Facts + ?Sized> {
    facts: &'a mut F,
    s: &'s Summaries,
    /// The parameters each local may reach.
    bits: FxHashMap<LocalId, u64>,
    /// The parameters each local may be a part of (bound or assigned to one), a subset of
    /// `bits`: a local also reaches what is stored into it (`const out = []; out.push(this.x)`),
    /// which a store into the local itself does not change (`out.push(other)`).
    alias: FxHashMap<LocalId, u64>,
    /// What the locals may be a part of, or hold (`super::links`).
    links: Links<LocalId>,
    followed: Followed<LocalId>,
    /// May the body name a function as a value ([`passed_fns`])?
    names_fns: bool,
    out: Summary,
    changed: bool,
    /// Spans of the calls `spawn` takes.
    spawned: FxHashSet<Span>,
    /// The functions called by name, whose summaries this one depends on.
    callees: FxHashSet<DefId>,
}

impl<F: Facts + ?Sized> Walk<'_, '_, F> {
    fn mentions(&mut self, e: &Expr) -> u64 {
        let bits = &self.bits;
        let local = |l: LocalId| bits.get(&l).copied().unwrap_or(0);
        let s = self.s;
        reach(self.facts, &s.sums, e, &local, &|n| s.captured(n))
    }

    fn add(&mut self, l: LocalId, b: u64) {
        let e = self.bits.entry(l).or_insert(0);
        if *e | b != *e {
            *e |= b;
            self.changed = true;
        }
    }

    /// Local `l` is bound or assigned to a value reaching `b`: it may be a part of those.
    fn add_alias(&mut self, l: LocalId, b: u64) {
        self.add(l, b);
        let e = self.alias.entry(l).or_insert(0);
        if *e | b != *e {
            *e |= b;
            self.changed = true;
        }
    }

    fn sources(&mut self, e: &Expr) -> Vec<LocalId> {
        let s = self.s;
        let mut out = vec![];
        sources(self.facts, &s.sums, e, &|n| s.captured(n), &mut out);
        out
    }

    /// Local `l` is `link` of what `e` gives (`super::links`).
    fn relate(&mut self, l: LocalId, link: Link, e: &Expr) {
        for t in self.sources(e) {
            self.changed |= self.links.add(l, link, t);
        }
    }

    /// `value`, which reaches `b`, stored into `place`; assigned there, or by a callee, which
    /// `own` says puts it into the object at `place` itself, not a part of it.
    fn store(&mut self, place: &Expr, value: &Expr, b: u64, (assigned, own): (bool, bool)) {
        let into = place_root(place).map_or_else(|| self.sources(place), |l| vec![l]);
        let itself = match &place.kind {
            E::Local(..) => own,
            // An assignment, into the object the place is a field or an element of.
            E::Field { base, .. } | E::Index { base, .. } => {
                assigned && matches!(base.kind, E::Local(..))
            }
            _ => false,
        };
        let held = self.sources(value);
        self.follow(&into, !itself, &held, b);
        if b == 0 {
            return;
        }
        let dest = match place_root(place) {
            // Into the local's own object: what the local is a part of.
            Some(l) if matches!(place.kind, E::Local(..)) => {
                self.alias.get(&l).copied().unwrap_or(0)
            }
            // Into a part of it, which may be one stored into it.
            Some(l) => self.bits.get(&l).copied().unwrap_or(0),
            None => self.mentions(place),
        };
        self.flow(b, dest);
    }

    /// What reaches `b` goes into what reaches `dest`.
    fn flow(&mut self, b: u64, dest: u64) {
        for i in bits_of(b) {
            for j in bits_of(dest) {
                if i != j && self.out.flows.insert((i, j)) {
                    self.changed = true;
                }
            }
        }
    }

    /// The locals `held`, which reach `b`, are stored into the locals `into` (`part`: into parts
    /// of what they hold), and so into what those are parts of.
    fn follow(&mut self, into: &[LocalId], part: bool, held: &[LocalId], b: u64) {
        for &l in into {
            for &h in held {
                self.changed |= self.links.add(l, Link::Holds, h);
            }
            if !self.followed.tells_more(&self.links, l, part, b) {
                continue;
            }
            for t in self.links.stored(l, part) {
                // What a parameter gets is told by the flows.
                if self.alias.get(&t).is_none_or(|&a| a == 0) {
                    self.add(t, b);
                }
            }
        }
    }

    /// The closure `n`, made here, may run: what it stores of one captured variable into another
    /// is stored.
    fn closure(&mut self, n: DefId) {
        let s = self.s;
        if s.wanted.as_ref().is_some_and(|w| !w.contains(&n)) {
            return;
        }
        let vars = s.captured(n);
        self.callees.insert(n);
        for &(i, j) in s.get(n).iter().flat_map(|sum| &sum.flows) {
            let (Some(&from), Some(&to)) = (vars.get(i), vars.get(j)) else {
                continue;
            };
            let [b, dest] = [from, to].map(|l| self.bits.get(&l).copied().unwrap_or(0));
            self.follow(&[to], true, &[from], b);
            self.flow(b, dest);
        }
    }

    fn bind(&mut self, p: &Pat, b: u64, of: &Expr) {
        let mut ls = vec![];
        pat_locals(p, &mut ls);
        for l in ls {
            self.add_alias(l, b);
            self.relate(l, Link::Part, of);
        }
    }

    /// `e` is the result, or one of them.
    fn returned(&mut self, e: &Expr) {
        let b = self.out.returns | self.mentions(e);
        self.changed |= b != self.out.returns;
        self.out.returns = b;
    }

    fn promise(&mut self, b: u64) {
        if self.out.promises | b != self.out.promises {
            self.out.promises |= b;
            self.changed = true;
        }
    }

    fn call<A: Borrow<Expr>>(&mut self, ty: TyId, span: Span, callee: &Callee, args: &[A]) {
        let bits: Vec<u64> = (args.iter()).map(|a| self.mentions(a.borrow())).collect();
        let fn_bits = match callee {
            Callee::Indirect(c) => self.mentions(c),
            _ => 0,
        };
        let skip = matches!(
            callee,
            Callee::Intrinsic(
                Intrinsic::Transfer
                    | Intrinsic::Share
                    | Intrinsic::Clone
                    | Intrinsic::Spawn
                    | Intrinsic::PromiseWiden
                    | Intrinsic::PromiseSame
                    | Intrinsic::MutexWith
                    | Intrinsic::LockRead
                    | Intrinsic::NeedsTransfer
                    | Intrinsic::NeedsDrop
                    | Intrinsic::DropMayDispose
                    | Intrinsic::GeneratorClosing
                    | Intrinsic::ModuleStateUsed
                    | Intrinsic::MayAlias
                    | Intrinsic::IsUnique
                    | Intrinsic::HoldsNull
                    | Intrinsic::IsExactClass
                    | Intrinsic::MayHoldPrimitive
                    | Intrinsic::AnyMethodCalled
                    | Intrinsic::NoteStdUse
                    | Intrinsic::StdUsed
                    | Intrinsic::HoldsDynamic
                    | Intrinsic::HoldsString
                    | Intrinsic::HoldsDynamicOrClass
            )
        );
        if let Callee::Intrinsic(Intrinsic::Spawn) = callee {
            // `spawn` transfers what it is given: the spawned call keeps nothing.
            self.spawned.extend(args.first().map(|a| a.borrow().span));
        }
        if skip {
            return;
        }
        if let Callee::Def(g, _) = callee {
            self.callees.insert(*g);
        } else if dispatched(callee) {
            let targets = self.s.dispatch.targets(span);
            self.callees.extend(targets.iter().map(|t| t.0));
        }
        let spawned = self.spawned.contains(&span);
        if self.facts.holds_promise(ty) && !spawned {
            let all = bits.iter().fold(fn_bits, |b, x| b | x);
            self.promise(all);
        }
        for (a, b) in call_flows(self.s, callee, span, args) {
            match b {
                // A call changes what is inside an argument; one whose type holds no shared
                // value (`u8[]`, `i64[]`, a struct of numbers) keeps nothing of another (as
                // `super::stores` checks a call's stores).
                Some(b) if !self.facts.holds_shared(args[b].borrow().ty) => {}
                Some(b) => {
                    let own = matches!(callee, Callee::Intrinsic(_));
                    self.store(args[b].borrow(), args[a].borrow(), bits[a], (false, own));
                }
                None => {
                    self.store_into_fn(fn_bits, bits[a]);
                    if let Callee::Indirect(c) = callee {
                        let (into, held) = (self.sources(c), self.sources(args[a].borrow()));
                        self.follow(&into, true, &held, bits[a]);
                    }
                }
            }
        }
        if !spawned {
            let p = self.s.promised(callee, span);
            let used = bits_of(p).filter_map(|a| bits.get(a)).fold(0, |b, x| b | x);
            self.promise(used);
            // A named function passed as a value, or inside one (`[f]`, `{ cb: f }`), is given
            // what the other arguments reach (`super::promises`).
            for (i, a) in args.iter().enumerate() {
                if !self.names_fns {
                    break;
                }
                for g in passed_fns(a.borrow()) {
                    if self.s.get(g).is_some_and(|s| s.promises != 0) {
                        self.callees.insert(g);
                        let others = bits.iter().enumerate().filter(|&(j, _)| j != i);
                        self.promise(others.fold(0, |b, (_, x)| b | x));
                    }
                }
            }
        }
    }

    /// A function value reaching `dest` given a value reaching `b`: it may keep it in what it
    /// captured.
    fn store_into_fn(&mut self, dest: u64, b: u64) {
        for i in bits_of(b) {
            for j in bits_of(dest) {
                if i != j && self.out.flows.insert((i, j)) {
                    self.changed = true;
                }
            }
        }
    }
}

/// The flows of the call at `span`: `(argument, destination)` pairs, the destination an argument
/// index or `None` for the function value called. A known callee follows its summary; any other
/// may store any argument into any argument it modifies, or keep it in the function value; a
/// dispatched call also does what the methods it may run do (`dispatched_flows`).
pub(super) fn call_flows<A: Borrow<Expr>>(
    s: &Summaries,
    callee: &Callee,
    span: Span,
    args: &[A],
) -> Vec<(usize, Option<usize>)> {
    if let Callee::Def(g, _) = callee {
        if let Some(sum) = s.get(*g) {
            // A constructor `new` runs (`Dispatch::as_ctor_call`): its `this` is the object the
            // `new` makes, holding the arguments stored into it (no flow into it adds to that),
            // so a store of `this` is a store of each of those.
            if let Some((_, this)) = s.dispatch.ctor(span).filter(|c| c.0 == *g) {
                let held = s.held(span, args.len().saturating_sub(this));
                let mut out = vec![];
                for &(a, b) in sum.flows.iter().filter(|f| f.1 >= this && f.1 < args.len()) {
                    if a >= this {
                        out.extend((a < args.len()).then_some((a, Some(b))));
                    } else {
                        out.extend(
                            held.iter()
                                .map(|h| h + this)
                                .filter(|&h| h != b)
                                .map(|h| (h, Some(b))),
                        );
                    }
                }
                return out;
            }
            return sum
                .flows
                .iter()
                .filter(|(a, b)| *a < args.len() && *b < args.len())
                .map(|&(a, b)| (a, Some(b)))
                .collect();
        }
    }
    dispatched_flows(s, callee, span, args).unwrap_or_else(|| unknown_flows(callee, args))
}

/// The flows of a call whose callee is not known: any argument into any argument it may modify,
/// and into a function value it calls.
fn unknown_flows<A: Borrow<Expr>>(callee: &Callee, args: &[A]) -> Vec<(usize, Option<usize>)> {
    if let Callee::Intrinsic(i) = callee {
        if let Some(kept) = any_keeps(*i, args.len()) {
            let kept = kept.map(|a| (a, Some(0)));
            // `apply` with an object: the function may store into that as well.
            let with = (2..args.len()).filter(|_| *i == Intrinsic::AnyApplyThis);
            return kept.chain(with.map(|a| (a, Some(1)))).collect();
        }
    }
    let mut out = vec![];
    for (b, d) in args.iter().map(A::borrow).enumerate() {
        // What another call gave (`b.errors.push(x)`) has no mode: of the builtins `push` changes
        // it, and a callee that isn't known may.
        let taken = match callee {
            Callee::Intrinsic(i) => b == 0 && *i == Intrinsic::ArrayPush,
            _ => true,
        };
        if is_place(d) && outer_mode(d) == Some(UseMode::BorrowMut) || taken && given(d) {
            out.extend((0..args.len()).filter(|a| *a != b).map(|a| (a, Some(b))));
        }
    }
    if matches!(callee, Callee::Indirect(_)) {
        out.extend((0..args.len()).map(|a| (a, None)));
    }
    out
}

/// Which of the `n` arguments of a builtin on an `any`, its first argument, that value may keep:
/// what is written into a member of it (`e.part = v`, `e[k] = v`), and what a function it is, or
/// a method it has, is called with, whose body is not known (#6833).
fn any_keeps(i: Intrinsic, n: usize) -> Option<std::ops::Range<usize>> {
    match i {
        Intrinsic::AnySet | Intrinsic::AnySetIndex => Some(2..n),
        Intrinsic::AnyCall | Intrinsic::AnyApply | Intrinsic::AnyApplyThis => Some(1..n),
        _ => None,
    }
}

/// The flows of a dispatched call whose targets are summarized: what the methods it may run
/// store (an argument into another, as `b.item = o`), and for targets found by name, what an
/// unknown callee may do. `None` for a call with no targets, or one not summarized.
fn dispatched_flows<A: Borrow<Expr>>(
    s: &Summaries,
    callee: &Callee,
    span: Span,
    args: &[A],
) -> Option<Vec<(usize, Option<usize>)>> {
    let targets = s.dispatch.targets(span);
    if !dispatched(callee) || targets.is_empty() {
        return None;
    }
    let mut out = vec![];
    for &t in targets {
        for &(a, b) in &s.get(t.0)?.flows {
            let arg = |p| s.dispatch.arg_of(t, p).filter(|&x| x < args.len());
            if let (Some(a), Some(b)) = (arg(a), arg(b)) {
                out.push((a, Some(b)));
            }
        }
    }
    // Targets found by name may not be all the call runs: it may do what any callee may as well.
    // Known targets do only what their summaries say, as a call by name does.
    if s.dispatch.by_name(span) {
        out.extend(unknown_flows(callee, args));
    }
    Some(out)
}

/// The use mode of a place's outermost node.
pub(super) fn outer_mode(e: &Expr) -> Option<UseMode> {
    match &e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => Some(*m),
        E::Downcast(x) => outer_mode(x),
        _ => None,
    }
}

impl<F: Facts + ?Sized> Visit for Walk<'_, '_, F> {
    fn stmt(&mut self, st: &Stmt) {
        match &st.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                let b = self.mentions(init);
                self.add_alias(*local, b);
                self.relate(*local, link_of(init), init);
            }
            S::LetPat { pat, init } => {
                let b = self.mentions(init);
                self.bind(pat, b, init);
            }
            S::ForOf { binding, iter, .. } => {
                let b = self.mentions(iter);
                self.bind(binding, b, iter);
            }
            S::Return(Some(e)) => self.returned(e),
            S::Try {
                body,
                catch: Some((Some(l), _)),
                ..
            } => thrown(body, &mut |x| {
                let b = self.mentions(x);
                self.add_alias(*l, b);
                self.relate(*l, Link::Part, x);
            }),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } => {
                let b = self.mentions(value);
                match place.kind {
                    // Rebinding a local only changes what it reaches.
                    E::Local(l, _) => {
                        self.add_alias(l, b);
                        self.relate(l, link_of(value), value);
                    }
                    _ => self.store(place, value, b, (true, false)),
                }
            }
            E::Call { callee, args } => self.call(e.ty, e.span, callee, args),
            E::Closure(n) => self.closure(*n),
            // A `new` is the call by name of its constructor (`Dispatch::as_ctor_call`).
            E::New { args, .. } => {
                let unit = self.s.dispatch.unit();
                let held = self.s.held(e.span, args.len());
                let made = self.s.dispatch.ctor_object(e.span, args, &held);
                if let (Some((c, this, made)), Some(unit)) = (made, unit) {
                    let all: Vec<&Expr> = std::iter::repeat_n(&made, this).chain(args).collect();
                    self.call(unit, e.span, &Callee::Def(c, vec![]), &all);
                }
            }
            E::Match { scrutinee, arms } => {
                let b = self.mentions(scrutinee);
                for a in arms {
                    self.bind(&a.pat, b, scrutinee);
                }
            }
            _ => {}
        }
    }
}

crate::units::codec::structs! {
    Summary { flows, promises, returns }
}
