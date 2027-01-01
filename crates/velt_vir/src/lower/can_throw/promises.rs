//! Which promises may reject, by the type of their values, in a program with one error type for
//! all: a `Promise<T>` of any other `T` keeps a plain `T` in its result slot, and who waits for it
//! has no test (promise_payloads.rs).
//!
//! A promise that rejects comes from an async function whose body may throw, from C or the host, or
//! from an intrinsic that makes one (`new Promise`'s heap future, `Promise.any`, a promise taken out
//! of an `any`). Each function has the value types of those it makes, in its own type parameters, and
//! hands them to its callers with the type arguments of the call: `promiseThen<T, U>` makes one of
//! `U`, so `p.then((n) => "" + n)` one of `string`. A generic function whose calls aren't all known
//! (a method in a table, a hook lowering calls) keeps its own: any `U`.
//! The promises a program settles by hand say by themselves whether anybody can reject them
//! (settlers.rs).
//! An `await` throws where a promise of that value type may reject; one of a type parameter's
//! always does, as a body has one answer for all its instances.
//!
//! Between a program and std's prebuilt objects no promise crosses (velt_common
//! `std_hooks/prebuilt.rs`) but one kept in memory by its address (`slotPut`): of its type every
//! promise counts as one that rejects, where it is put and where it is taken.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::HOOKS;
use velt_sema::hir::{
    self, Def, DefId, Intrinsic as I, LocalId, Mentions, Program, TyId, TyKind, TyTable,
};

use super::settlers::Makers;
use super::solve::{Node, Solver};
use super::types::{alike, fill, Binds};
use super::{CanThrow, Source};

/// How many value types one function makes promises of; one with more makes any.
const MOST: usize = 48;

/// What a body makes and calls, for this alone.
#[derive(Default, PartialEq)]
pub(super) struct Walked {
    /// The functions called or made values, and the classes made, each with its type arguments; a
    /// closure, in the terms of the function it is in, as [`Source::Body`].
    pub calls: FxHashSet<Source>,
    /// The value types of the promises it makes that may reject.
    pub values: Vec<TyId>,
    /// It may make one of any (settlers.rs).
    pub any: bool,
    /// The value types of those it makes with an executor, each with that.
    pub executors: Vec<(TyId, Option<DefId>)>,
    /// Its parameter that is an executor's `reject`, and whether it reads that.
    pub reject: Option<LocalId>,
    pub reject_read: bool,
    pub makers: Makers,
}

impl Walked {
    /// Does it make no promise that rejects itself? (That it reads its `reject` says something only where it is
    /// an executor, of the body that makes the promise.)
    pub(super) fn makes_none(&self) -> bool {
        self.values.is_empty() && self.executors.is_empty() && !self.any
    }

    /// Does it have what `other` has but for the calls, whose functions are called by `name` there?
    pub(super) fn same_but_calls(&self, other: &Walked, name: impl Fn(DefId) -> DefId) -> bool {
        let executors = (self.executors.iter()).map(|&(t, d)| (t, d.map(&name)));
        executors.eq(other.executors.iter().copied())
            && self.values == other.values
            && self.any == other.any
            && (self.reject, self.reject_read) == (other.reject, other.reject_read)
            && self.makers == other.makers
    }

    pub(super) fn value(&mut self, types: &TyTable, t: TyId) {
        let t = held_in_the_end(types, t);
        if !self.values.contains(&t) {
            self.values.push(t);
        }
    }

    /// An intrinsic gives a value of type `ret`, made of `args`.
    pub(super) fn intrinsic(&mut self, p: &Program, i: I, args: &[hir::Expr], ret: TyId) {
        let types = &p.types;
        // The executor's own have no slot for an error (async_fn/foreign_promise.rs).
        let leaf = matches!(i, I::Sleep | I::YieldNow | I::PromiseAt);
        let put = matches!(i, I::SlotPut | I::SlotStore | I::SlotTransfer);
        let ret = match (put, args.last()) {
            (true, Some(x)) => x.ty,
            _ => ret,
        };
        if leaf || !may_hold_promise(types, ret) {
            return;
        }
        let mut out = vec![];
        promises_in(p, ret, &mut FxHashSet::default(), &mut out);
        if out.is_empty() {
            return;
        }
        // One it was given goes on as it is, or as the promise of it and others.
        let mut given = vec![];
        if i != I::PromiseAny && !put && !args.iter().any(|a| dynamic(p, a.ty)) {
            for a in args {
                promises_in(p, a.ty, &mut FxHashSet::default(), &mut given);
            }
        }
        out.retain(|t| !given.contains(t));
        out.into_iter().for_each(|t| self.value(types, t));
    }

    /// What C or the host gives.
    pub(super) fn given(&mut self, p: &Program, ret: TyId) {
        if let TyKind::Promise(v, _) = p.types.kind(ret) {
            self.value(&p.types, *v);
        }
    }
}

/// `T` of `T[]`, `T[][]`, …: `Promise.all` reads both slots as one (promise_payloads.rs).
fn held_in_the_end(types: &TyTable, mut t: TyId) -> TyId {
    while let TyKind::Array(e) = types.kind(t) {
        t = *e;
    }
    t
}

/// Is `t` (of `types`, which begin with the program's) one of the types a value of any type may
/// have?
fn dynamic_in(p: &Program, types: &TyTable, t: TyId) -> bool {
    matches!(types.kind(t), TyKind::Dyn(d, _)
        if [p.unknown, p.object, p.function].contains(&Some(*d))
            || p.any_impl.is_some_and(|i| p.impls[i as usize].iface == *d))
}

pub(super) fn dynamic(p: &Program, t: TyId) -> bool {
    dynamic_in(p, &p.types, t)
}

/// Not one of the kinds that hold nothing, which most intrinsics give.
fn may_hold_promise(types: &TyTable, t: TyId) -> bool {
    !matches!(
        types.kind(t),
        TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_)
    )
}

/// May a value of type `t` hold a promise ([`promises_in`])?
pub(super) fn makes_promise(p: &Program, t: TyId) -> bool {
    let mut out = vec![];
    promises_in(p, t, &mut FxHashSet::default(), &mut out);
    !out.is_empty()
}

/// The value types of the promises in a value of type `t`: itself, its parts and fields, what its
/// functions and methods give.
fn promises_in(p: &Program, t: TyId, seen: &mut FxHashSet<TyId>, out: &mut Vec<TyId>) {
    if !may_hold_promise(&p.types, t) || !seen.insert(t) {
        return;
    }
    let mut all = |ts: &[TyId], out: &mut Vec<TyId>| {
        ts.iter().for_each(|&t| promises_in(p, t, seen, out));
    };
    match p.types.kind(t) {
        TyKind::Promise(v, _) => {
            out.push(held_in_the_end(&p.types, *v));
            all(&[*v], out);
        }
        TyKind::Adt(d, xs) => {
            all(xs, out);
            // (In the class's own parameters: what those are is in `xs`.)
            if let Def::Adt(a) = p.def(*d) {
                a.fields.iter().for_each(|f| all(&[f.ty], out));
            }
        }
        // (What an interface's methods give is made by them, or by the adapter that converts it.)
        TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => all(xs, out),
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) => {
            all(&[*x], out);
        }
        TyKind::Map(a, b) | TyKind::Result(a, b) => all(&[*a, *b], out),
        TyKind::FnPtr { ret, .. } => all(&[*ret], out),
        _ => {}
    }
}

impl Solver<'_, '_> {
    /// The value types of the program's promises that may reject ([`CanThrow::promises`]), once the
    /// bodies that throw are known.
    pub(super) fn find_promises(&mut self) {
        let p = self.p;
        if p.types.one_error.is_none() {
            return;
        }
        self.out.promising = None;
        // A proxy's trap gives whoever calls through it a promise from anywhere.
        if self.proxies {
            self.out.promises = None;
            return;
        }
        let walked = std::mem::take(&mut self.walked);
        // What an object with settlers in a class's own type parameters is, or a view of one.
        let viewed = p.object_views.pairs.iter().any(|&(s, t)| {
            let mut w = Walked {
                makers: self.makers,
                ..Walked::default()
            };
            w.viewed(p, s);
            w.viewed(p, t);
            w.any || !w.values.is_empty()
        });
        let any = walked.iter().find(|(_, w)| w.any).map(|(n, _)| *n);
        if viewed || any.is_some() {
            if super::ask::explains() {
                let by = any.map_or("a view", |n| self.named(n));
                eprintln!("can_throw: any promise may reject: {by}");
            }
            self.walked = walked;
            self.out.promises = None;
            return;
        }
        let mut hooks: Option<FxHashSet<&'static str>> = None;
        let reading: FxHashSet<DefId> = (walked.iter().filter(|(_, w)| w.reject_read))
            .filter_map(|(n, _)| match n {
                Node::Fn(d) => Some(*d),
                _ => None,
            })
            .collect();
        // An async function of std's that nothing the program runs calls and no table has makes none:
        // a reload keeps the code of std that only the version before used. (Should lowering call one
        // after all, the error it is found not to have asks for another pass, `missed`.) What a method
        // calls counts: one called through an `any` has no caller here.
        let std_fn = |n: &Node, of: fn(&hir::FnDef) -> bool| {
            matches!(n, Node::Fn(d) if matches!(p.def(*d), Def::Fn(f)
                if of(f) && super::solve::is_std(&f.name)))
        };
        let mut open: Vec<Node> = (walked.iter().map(|(n, _)| *n))
            .filter(|n| !std_fn(n, |f| f.self_ty.is_none()) || self.elsewhere(*n, &mut hooks))
            .collect();
        let mut read: FxHashSet<Node> = open.iter().copied().collect();
        let mut bodies: FxHashMap<Node, Vec<&Walked>> = FxHashMap::default();
        for (n, w) in &walked {
            bodies.entry(*n).or_default().push(w);
        }
        let mut called: FxHashSet<Node> = FxHashSet::default();
        while let Some(n) = open.pop() {
            let calls = (bodies.get(&n).into_iter().flatten()).flat_map(|w| &w.calls);
            for (to, _) in calls.filter_map(callee) {
                called.insert(to);
                if read.insert(to) {
                    open.push(to);
                }
            }
        }
        let uncalled: FxHashSet<Node> = (walked.iter().map(|(n, _)| *n))
            .filter(|n| std_fn(n, |f| f.is_async) && !called.contains(n))
            .filter(|n| !self.elsewhere(*n, &mut hooks))
            .collect();
        let mut own: FxHashMap<Node, Vec<TyId>> = FxHashMap::default();
        for (n, w) in &walked {
            if uncalled.contains(n) {
                continue;
            }
            if !w.values.is_empty() {
                own.insert(*n, w.values.clone());
            }
            for t in self.executors_that_reject(w, &reading) {
                let its = own.entry(*n).or_default();
                if !its.contains(&t) {
                    its.push(t);
                }
            }
            let Node::Fn(d) = n else { continue };
            if self.makers.settled == Some(*d) {
                continue;
            }
            let Def::Fn(f) = p.def(*d) else { continue };
            if f.is_async && !f.is_generator && self.yes.contains(&Node::Body(*d)) {
                let v = match p.types.kind(f.ret) {
                    TyKind::Promise(v, _) => *v,
                    _ => f.ret,
                };
                let v = held_in_the_end(&p.types, v);
                let its = own.entry(*n).or_default();
                if !its.contains(&v) {
                    its.push(v);
                }
            }
        }
        let mut callers: FxHashMap<Node, Vec<usize>> = FxHashMap::default();
        for (i, (_, w)) in walked.iter().enumerate() {
            for (of, _) in w.calls.iter().filter_map(callee) {
                callers.entry(of).or_default().push(i);
            }
        }
        // From callee to caller, until nothing is new.
        let mut open: Vec<Node> = own.keys().copied().collect();
        let mut any: FxHashSet<Node> = FxHashSet::default();
        while let Some(n) = open.pop() {
            for &i in callers.get(&n).into_iter().flatten() {
                let (to, w) = &walked[i];
                let mut new = own.get(to).cloned().unwrap_or_default();
                let before = new.len();
                for (_, targs) in w.calls.iter().filter_map(callee).filter(|(of, _)| *of == n) {
                    for t in own.get(&n).cloned().unwrap_or_default() {
                        // One in no parameter is the program's already, whoever makes it.
                        if !self.types.may_mention(t, Mentions::PARAM) {
                            continue;
                        }
                        let t = match targs {
                            Some(targs) => {
                                let binds: Binds = targs.iter().map(|&t| Some(t)).collect();
                                fill(self.types, t, &binds)
                            }
                            None => t,
                        };
                        let t = held_in_the_end(self.types, t);
                        if !new.contains(&t) {
                            new.push(t);
                        }
                    }
                }
                if new.len() > MOST {
                    any.insert(*to);
                } else if new.len() != before {
                    own.insert(*to, new);
                    open.push(*to);
                }
            }
        }
        // A call hands its caller types in type parameters, and std's functions it alone reaches are read by it.
        let mut open: Vec<Node> = (walked.iter().map(|(n, _)| *n))
            .filter(|n| std_fn(n, |f| f.is_async))
            .collect();
        let mut reaching: FxHashSet<Node> = open.iter().copied().collect();
        while let Some(n) = open.pop() {
            for &i in callers.get(&n).into_iter().flatten() {
                if reaching.insert(walked[i].0) {
                    open.push(walked[i].0);
                }
            }
        }
        reaching.retain(|n| std_fn(n, |f| f.self_ty.is_none()) && !self.elsewhere(*n, &mut hooks));
        let open = |t: &TyId| self.types.may_mention(*t, Mentions::PARAM);
        reaching.extend((own.iter().filter(|(_, ts)| ts.iter().any(open))).map(|(n, _)| *n));
        self.out.promising = Some(reaching);
        self.walked = walked;
        if !any.is_empty() {
            self.out.promises = None;
            return;
        }
        let mut all = vec![];
        for (n, ts) in own {
            for t in ts {
                let known = self.types.may_mention(t, Mentions::PARAM)
                    && callers.contains_key(&n)
                    && !self.elsewhere(n, &mut hooks);
                if !known && !all.contains(&t) {
                    if super::ask::explains() {
                        let of = self.named(n);
                        eprintln!(
                            "can_throw: {of} makes promises that reject: {:?}",
                            self.types.kind(t)
                        );
                    }
                    all.push(t);
                }
            }
        }
        all.sort_unstable();
        self.out.promises = Some(all);
    }

    /// The value types of the promises `w` makes with an executor that reads its `reject`, one of
    /// `reading`, or may throw (one that throws by its type parameters may).
    fn executors_that_reject(&self, w: &Walked, reading: &FxHashSet<DefId>) -> Vec<TyId> {
        let rejects = |d: DefId| {
            let n = Node::Fn(d);
            reading.contains(&d)
                || self.yes.contains(&n)
                || self.by.get(&n).is_some_and(|by| !by.is_empty())
        };
        (w.executors.iter())
            .filter(|(_, d)| d.is_none_or(rejects))
            .map(|&(t, _)| held_in_the_end(self.types, t))
            .collect()
    }

    fn named(&self, n: Node) -> &'_ str {
        match n {
            Node::Fn(d) => match self.p.def(d) {
                Def::Fn(f) => f.name.as_str(),
                _ => "?",
            },
            _ => "a class's fields",
        }
    }

    /// Is `n` called from where no body says it: through a table, or by lowering?
    fn elsewhere(&self, n: Node, hooks: &mut Option<FxHashSet<&'static str>>) -> bool {
        let Node::Fn(d) = n else { return false };
        // (One missed may have an instance no call here shows.)
        if self.tabled.contains(&d) || self.missed.contains(&d) {
            return true;
        }
        let Def::Fn(f) = self.p.def(d) else {
            return true;
        };
        // (`g.return(v)` of a generator held in an `any`: any_generator.rs.)
        let returns = velt_common::std_key!(generator_return_value).to_string();
        if f.name.rsplit('.').next() == Some(returns.as_str()) {
            return true;
        }
        hooks
            .get_or_insert_with(|| HOOKS.iter().map(|h| h.qualified()).collect())
            .contains(f.name.as_str())
    }
}

/// Whom a call is of, with the type arguments (`None`: the caller's own).
pub(super) fn callee(s: &Source) -> Option<(Node, Option<&[TyId]>)> {
    match s {
        Source::Fn(d, targs) => Some((Node::Fn(*d), Some(targs))),
        Source::Body(d) => Some((Node::Fn(*d), None)),
        Source::Inits(d, targs) => Some((Node::Inits(*d), targs.as_deref())),
        _ => None,
    }
}

impl CanThrow {
    /// May a promise of a `t` (of lowering's types) reject?
    pub(super) fn promise(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        let t = held_in_the_end(types, t);
        let Some(made) = &self.promises else {
            return true;
        };
        dynamic_in(p, types, t) || made.iter().any(|&m| makes(p, types, m, t))
    }
}

/// May a promise of a `made` be one of an `asked`? As [`alike`], but for a generic union: that may
/// be left with one of its members, and with nothing else.
fn makes(p: &Program, types: &TyTable, made: TyId, asked: TyId) -> bool {
    let one = |t: TyId| alike(p, types, t, asked, &mut vec![]);
    let TyKind::Adt(d, xs) = types.kind(made) else {
        return one(made);
    };
    let Def::Enum(e) = p.def(*d) else {
        return one(made);
    };
    if !e.is_union || xs.is_empty() {
        return one(made);
    }
    let same = matches!(types.kind(asked), TyKind::Adt(o, _) if o == d
        || matches!(p.def(*o), Def::Enum(e) if e.is_union));
    // (Beside a `null` it may be left with one or none.)
    let core = match types.kind(asked) {
        TyKind::Option(x, _) => *x,
        _ => asked,
    };
    let one = |t: TyId| {
        [asked, core]
            .iter()
            .any(|&x| alike(p, types, t, x, &mut vec![]))
    };
    let mut members = e.variants.iter().flat_map(|v| &v.payload);
    same || members.any(|&m| match types.kind(m) {
        TyKind::Param(n) => xs.get(*n as usize).is_none_or(|&x| one(x)),
        _ => one(m),
    })
}
