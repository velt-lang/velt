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

use super::both::{of_puts, stored, Both, Put, Ways};
use super::dispatch::{dispatched, Dispatch};
use super::facts::{Facts, Remembered, TypeFacts};
use super::flows::call_flows;
use super::gives::{passed_fns, thrown, Sums};
use super::links::{link_of, sources, Link, Links};
use super::of_unit::Holding;
use super::regions::{pat_locals, reach};
use crate::body::places::place_root;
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
    /// Arguments the result may hold a part of, as the body returns it ([`Summary::returned`]): also those a
    /// part of the result was stored into (`this.last = o; return o;`).
    returns: u64,
    /// Those of them only because the result was stored into them: it is a new object, and no part of what they held.
    pub(super) gives: u64,
    /// The pairs of arguments that one object goes into (`super::both`).
    pub(super) both: BTreeSet<Both>,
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
    /// The summaries without what comes only of results that were also stored into an argument (`super::made`), of
    /// the functions where they differ.
    pub(super) firm: Sums,
    /// The summaries that are being computed are those.
    pub(super) in_firm: bool,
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
            firm: Sums::default(),
            in_firm: false,
        };
        let mut handing: FxHashSet<DefId> = FxHashSet::default();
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
                velt_common::give_up::point();
                if let (Some(&at), Some(cs)) = (last_run.get(&d), callees.get(&d)) {
                    if cs.iter().all(|g| changed_at.get(g).is_none_or(|&c| c < at)) {
                        continue;
                    }
                }
                let Some((mut new, cs, hands)) = s.one(cx, &mut learned, d) else {
                    continue;
                };
                run += 1;
                if hands {
                    handing.insert(d);
                }
                last_run.insert(d, run);
                callees.insert(d, cs);
                let n = changes.entry(d).or_insert(0);
                if *n >= SETTLE {
                    if let Some(old) = s.sums.get(&d) {
                        new.flows.extend(old.flows.iter().copied());
                        new.promises |= old.promises;
                        new.returns |= old.returns;
                        new.gives &= old.gives;
                        new.both.extend(old.both.iter().copied());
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
                s.find_firm(cx, &mut learned, handing, &callees);
                return s;
            }
        }
    }

    /// The summary of `d` by its callees' current ones, those callees, and whether its result may hold an argument
    /// only because it was stored into that.
    pub(super) fn one(
        &self,
        cx: &mut Ctx,
        learned: &mut TypeFacts,
        d: DefId,
    ) -> Option<(Summary, FxHashSet<DefId>, bool)> {
        let std = (cx.try_fn(d)).is_some_and(|f| cx.scopes[f.module].is_std);
        if cx.is_frozen(d) {
            let Some(Def::Fn(f)) = cx.defs.get(d.0 as usize).and_then(|x| x.as_ref()) else {
                return None;
            };
            return Some(summarize(learned, self, (d, std), f));
        }
        let f = cx.defs.lend(d)?;
        let facts = learned;
        let r = summarize(&mut Remembered { cx, facts }, self, (d, std), &f);
        cx.defs.give(d, f);
        Some(r)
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
        self.hidden_promised(span)
            | match callee {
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

    pub(super) fn is_wanted(&self, d: DefId) -> bool {
        self.wanted.as_ref().is_none_or(|w| w.contains(&d))
    }

    /// The variables closure `n`, made in a summarized body, captures.
    pub(super) fn captured(&self, n: DefId) -> Vec<LocalId> {
        self.captures.get(&n).cloned().unwrap_or_default()
    }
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
    (d, std): (DefId, bool),
    f: &FnDef,
) -> (Summary, FxHashSet<DefId>, bool) {
    let mut w = Walk {
        facts,
        s,
        bits: FxHashMap::default(),
        alias: FxHashMap::default(),
        links: Links::default(),
        given: FxHashMap::default(),
        params: f.params.iter().map(|p| p.local).collect(),
        puts: vec![],
        both: BTreeSet::new(),
        std,
        hands: false,
        made: FxHashMap::default(),
        held: 0,
        at: Span::DUMMY,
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
        w.puts.clear();
        visit::block(&f.body.block, &mut w);
        if let Some(v) = &f.body.block.value {
            w.returned(v);
        }
        // A promise, or a generator, holds what its body may still use.
        if f.is_async || f.is_generator {
            w.out.returns = u64::MAX;
        }
        if !w.changed {
            if w.puts.len() > 1 {
                let more = of_puts(&w.puts, &Ways::of(&f.body.block), |l| w.param(l));
                w.both.extend(more);
            }
            w.out.both = std::mem::take(&mut w.both);
            w.out.gives = w.out.returns & !w.held;
            return (w.out, w.callees, w.hands);
        }
    }
}

pub(super) struct Walk<'a, 's, F: Facts + ?Sized> {
    pub(super) facts: &'a mut F,
    pub(super) s: &'s Summaries,
    /// The parameters each local may reach.
    pub(super) bits: FxHashMap<LocalId, u64>,
    /// The parameters each local may be a part of (bound or assigned to one), a subset of
    /// `bits`: a local also reaches what is stored into it (`const out = []; out.push(this.x)`),
    /// which a store into the local itself does not change (`out.push(other)`).
    pub(super) alias: FxHashMap<LocalId, u64>,
    /// What the locals may be a part of, or hold (`super::links`).
    pub(super) links: Links<LocalId>,
    /// The parameters that what each local is or holds was stored into.
    pub(super) given: FxHashMap<LocalId, u64>,
    pub(super) params: Vec<LocalId>,
    /// The stores into what parameters reach, and the calls that put one object into two (`super::both`).
    pub(super) puts: Vec<Put>,
    pub(super) both: BTreeSet<Both>,
    /// A function of the library: what its calls give is told by its types (`super::gives`), and none puts an object
    /// into two arguments.
    pub(super) std: bool,
    /// The result may hold an argument only because it was stored into that.
    hands: bool,
    /// The locals declared as an object that a call made and stored into what reaches these parameters.
    pub(super) made: FxHashMap<LocalId, u64>,
    /// The parameters that the results may be a part of by themselves.
    held: u64,
    /// The store the walk is at.
    pub(super) at: Span,
    /// May the body name a function as a value ([`passed_fns`])?
    names_fns: bool,
    out: Summary,
    pub(super) changed: bool,
    /// Spans of the calls `spawn` takes.
    spawned: FxHashSet<Span>,
    /// The functions called by name, whose summaries this one depends on.
    callees: FxHashSet<DefId>,
}

impl<F: Facts + ?Sized> Walk<'_, '_, F> {
    pub(super) fn mentions(&mut self, e: &Expr) -> u64 {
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

    pub(super) fn sources(&mut self, e: &Expr) -> Vec<LocalId> {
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
        if !self.std {
            let itself = matches!(stored(value).kind, E::Local(..));
            self.give(&held, dest, itself);
            self.made_goes(value, dest);
        }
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
            for t in self.links.given(l, part, b) {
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
        if !s.is_wanted(n) {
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
        let mut b = self.out.returns | self.mentions(e);
        let own = b;
        if self.made_by(e).is_none() {
            self.held |= self.mentions(e);
        }
        for of in self.sources(e) {
            for l in self.links.reached(of) {
                b |= self.given.get(&l).copied().unwrap_or(0);
            }
        }
        self.hands |= b != own;
        if self.s.in_firm {
            b = own;
        }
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
                    | Intrinsic::PromiseRejects
                    | Intrinsic::MayAlias
                    | Intrinsic::IsUnique
                    | Intrinsic::HoldsNull
                    | Intrinsic::IsExactClass
                    | Intrinsic::IsObject
                    | Intrinsic::MayHoldPrimitive
                    | Intrinsic::AnyMethodCalled
                    | Intrinsic::NoteStdUse
                    | Intrinsic::StdUsed
                    | Intrinsic::HoldsDynamic
                    | Intrinsic::HoldsString
                    | Intrinsic::OwnHashBySecret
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
        (self.callees).extend(self.s.dispatch.hidden(span).iter().map(|t| t.0));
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
        if !self.std {
            self.puts_both((callee, span), args, &bits);
        }
        self.at = span;
        for (a, b) in call_flows(self.s, callee, span, args) {
            match b {
                // A call changes what is inside an argument; one whose type holds no shared
                // value (`u8[]`, `i64[]`, a struct of numbers) keeps nothing of another (as
                // `super::stores` checks a call's stores).
                Some(b) if !self.facts.holds_shared(args[b].borrow().ty) => {}
                // A closure that stores nothing keeps nothing of what it is given (`xs.findIndex((x) => x == j)`).
                Some(b) if self.s.stores_none(args[b].borrow()) => {
                    let dest = self.mentions(args[b].borrow());
                    self.flow(bits[a], dest);
                }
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
            let named = if self.names_fns { args } else { &[] };
            for (i, a) in named.iter().enumerate() {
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
                if let Some(into) = self.made_by(init) {
                    self.made.insert(*local, into);
                    self.puts.push(Put {
                        what: *local,
                        itself: true,
                        into,
                        at: init.span,
                    });
                }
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
                    _ => {
                        self.at = e.span;
                        self.store(place, value, b, (true, false));
                    }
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
    Summary { flows, promises, returns, gives, both }
}
