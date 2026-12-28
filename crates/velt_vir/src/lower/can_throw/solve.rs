//! The answers of a program, by what calls what.

use std::collections::BTreeSet;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::{hook_index, HOOKS};
use velt_sema::hir::{self, Def, DefId, Mentions, Program, TyId, TyKind, TyTable};

use super::super::any_proxy::PRELUDE_PROXY;
use super::super::array_view_ops::STABLE_SORT;
use super::promises::Walked;
use super::settlers::{reject_param, Makers};
use super::types::{alike, fill, Binds};
pub(super) use super::which::{firsts, is_std, quiet_call, slot_class};
use super::which::{BARE_CALLS, FLAT_MAP, IS_GONE};
use super::{may_throw, scan, CanThrow, Closures, Made, Source, Standing, Viewed, CHAIN};

/// How many function types a generic function may throw by; one with more throws.
const MOST: usize = 24;

/// What an answer is of.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Node {
    Fn(DefId),
    Slot(DefId, u32),
    /// The body of an async function, for all its instances.
    Body(DefId),
    /// The accessors and traps of the program an operation on an `any` can run.
    Getter,
    /// The functions an `any` can hold, and the members of what one holds (held.rs).
    Held,
    /// The methods that write an object's text.
    Text,
    Inits(DefId),
    /// The body of a generator function: what its steps throw.
    Steps(DefId),
    /// A value of this function type, or a generator of this type.
    Value(TyId),
}

pub(super) struct Solver<'p, 't> {
    pub(super) p: &'p Program,
    pub(super) types: &'t mut TyTable,
    pub(super) out: CanThrow,
    /// What each body calls and makes for promises.rs, and the functions in tables.
    pub(super) walked: Vec<(Node, Walked)>,
    pub(super) tabled: FxHashSet<DefId>,
    /// Those an earlier pass found to throw where nothing was found in them.
    pub(super) missed: BTreeSet<DefId>,
    /// The bodies that `await` a promise, with the type of its value.
    awaits: Vec<(TyId, Node)>,
    /// What throws in each function that may, and in the first values of each class's fields.
    sources: Vec<(Node, Vec<Source>)>,
    /// The functions whose answer is for any type arguments: members of a slot, async functions.
    fixed: FxHashSet<DefId>,
    /// The function types a generic function or class throws by, in its own parameters.
    pub(super) by: FxHashMap<Node, Vec<TyId>>,
    /// The functions made values, those named with their type arguments.
    pub(super) made: Vec<(TyId, DefId, Option<Vec<TyId>>)>,
    /// The generator functions, with the type of what each gives.
    generated: Vec<(TyId, DefId)>,
    /// The generated functions, of which each instance has its own answer (generated.rs).
    instances: FxHashSet<DefId>,
    /// The classes of generators: of sync and of async ones.
    generators: [Option<DefId>; 2],
    /// The types of views of objects with accessors, and what those throw.
    pub(super) views: scan::Views,
    /// The types no proxy stands in for (standing.rs).
    never_proxies: FxHashSet<DefId>,
    /// std's `anyLooseEq` (`Scan::loose_eq`).
    loose_eq: Option<DefId>,
    /// The closure a callee is known to hold (known_calls.rs).
    pub(super) known: Option<Closures<'t>>,
    /// May an operation on a proxy throw?
    pub(super) traps: bool,
    /// The array types whose values may be views (`Scan::arrays`).
    pub(super) viewed: Viewed,
    /// The record types whose values may be views (record_views.rs).
    pub(super) records: Viewed,
    /// Do instances of one shape share a body in this build (shape/mod.rs)?
    pub(super) shapes: bool,
    /// Does the program have std's `Proxy`?
    pub(super) proxies: bool,
    /// And a handler that may have a trap (`has_trap`)?
    pub(super) trapped: bool,
    /// Does the program make a proxy whose handler std writes (`traps::handler_by_std`)?
    pub(super) any_handler: bool,
    /// Does the program make a proxy itself ([`scan::Scan::makes_proxy`])? (A module whose bodies aren't
    /// read here has to say so for them.)
    pub(super) makes_proxy: bool,
    /// Does std run accessors on another object than their own (`Intrinsic::AnyAccessor`)?
    pub(super) asks_accessors: bool,
    pub(super) makers: Makers,
    /// Who throws when the node does.
    then: FxHashMap<Node, Vec<Node>>,
    /// The function types asked about.
    values: FxHashSet<TyId>,
    pub(super) yes: FxHashSet<Node>,
    work: Vec<Node>,
}

impl<'p, 't> Solver<'p, 't> {
    pub(super) fn new(
        p: &'p Program,
        types: &'t mut TyTable,
        standing: &Standing,
        known: Option<Closures<'t>>,
    ) -> Self {
        let loose_eq = HOOKS[hook_index::any_loose_eq].qualified();
        Solver {
            p,
            types,
            out: CanThrow::default(),
            walked: vec![],
            tabled: FxHashSet::default(),
            missed: BTreeSet::new(),
            awaits: vec![],
            sources: vec![],
            fixed: FxHashSet::default(),
            by: FxHashMap::default(),
            made: vec![],
            generated: vec![],
            instances: FxHashSet::default(),
            generators: [false, true].map(|is_async| {
                let mut all = (0..p.defs.len() as u32).map(DefId);
                all.find(|&d| super::generators(p, d, is_async))
            }),
            views: scan::views(p),
            never_proxies: super::standing::never_proxies(p, standing),
            known,
            loose_eq: (p.types.one_error)
                .and_then(|_| {
                    p.defs
                        .iter()
                        .position(|d| matches!(d, Def::Fn(f) if f.name == loose_eq))
                })
                .map(|i| DefId(i as u32)),
            traps: false,
            viewed: standing.arrays.clone(),
            records: standing.records.clone(),
            shapes: false,
            proxies: (p.defs.iter())
                .any(|d| matches!(d, Def::Adt(a) if !a.absent && a.name == PRELUDE_PROXY)),
            trapped: false,
            any_handler: false,
            makes_proxy: false,
            asks_accessors: false,
            makers: Makers::of(p),
            then: FxHashMap::default(),
            values: FxHashSet::default(),
            yes: FxHashSet::default(),
            work: vec![],
        }
    }

    pub(super) fn solve(mut self, missed: &BTreeSet<DefId>) -> CanThrow {
        self.read(missed);
        self.missed.clone_from(missed);
        self.accessors_made();
        self.find_by();
        self.find_made();
        self.edges();
        self.spread();
        // A body that awaits a promise of some type throws where those reject, which another body
        // that throws may be the first to do.
        loop {
            self.find_promises();
            let mut again = false;
            for (v, n) in std::mem::take(&mut self.awaits) {
                match self.out.promise(self.p, self.types, v) {
                    true => {
                        again |= !self.yes.contains(&n);
                        self.yes(n);
                    }
                    false => self.awaits.push((v, n)),
                }
            }
            if !again {
                break;
            }
            self.spread();
        }
        self.finish()
    }

    /// What each body has.
    fn read(&mut self, missed: &BTreeSet<DefId>) {
        let p = self.p;
        let traps = (p.proxy_field_errors || self.proxies) && p.types.one_error.is_some();
        self.traps = traps;
        self.out.runs_traps = traps || !self.views.is_empty();
        for (i, def) in p.defs.iter().enumerate() {
            let d = DefId(i as u32);
            match def {
                Def::Fn(f) => {
                    // (An entry of std's prebuilt object is one function in every program.)
                    if p.types.one_error.is_some()
                        && (BARE_CALLS.contains(&f.name.as_str())
                            || velt_sema::entries::is_entry(p, d))
                    {
                        self.out.plain.insert(d);
                    }
                    #[cfg(debug_assertions)]
                    super::stored::check(p, self.types, f);
                    let ctor = super::standing::constructs(p, d, f);
                    // (A module of entries may be compiled into an object of its own.)
                    let shared = (p.types.one_error.is_some())
                        .then(|| f.name.split("::").next())
                        .flatten()
                        .is_some_and(velt_common::std_hooks::prebuilt::entry_module);
                    let sure = is_std(&f.name) && !self.says_throws(f) && !missed.contains(&d);
                    let mut raw = vec![];
                    let mut found = self.body(Node::Fn(d), |w| {
                        w.traps = traps;
                        w.ctor = ctor;
                        w.sure = sure;
                        w.locals = &f.body.locals;
                        if let Some(k) = &mut w.walked {
                            k.reject = reject_param(p, f);
                        }
                        w.block(&f.body.block);
                        raw = std::mem::take(&mut w.raw);
                    });
                    for t in raw.into_iter().filter(|_| shared) {
                        if !self.out.raw.contains(&t) {
                            self.out.raw.push(t);
                        }
                    }
                    #[cfg(test)]
                    if super::missing::ignored(&f.name) {
                        found.clear();
                    }
                    if missed.contains(&d) {
                        found.push(Source::Always);
                    }
                    if f.is_async || f.is_generator {
                        // Its errors are its promise's or its generator's, whose types say so.
                        self.fixed.insert(d);
                        self.yes(Node::Fn(d));
                        if !f.is_generator {
                            self.sources.push((Node::Body(d), found));
                        } else if !f.is_async || p.types.one_error.is_some() {
                            self.sources.push((Node::Steps(d), found));
                            self.steps(d, f);
                        }
                    } else if self.type_throws(f) {
                        let mut found = found;
                        if f.name == STABLE_SORT {
                            found.push(self.view_sort());
                        }
                        // (It asks for the text of a `K` where that is a string alone.)
                        if f.name == IS_GONE {
                            found.clear();
                        }
                        // (It casts to what `Array.isArray` has just told.)
                        if f.name == FLAT_MAP {
                            found.retain(|s| !matches!(s, Source::Always));
                        }
                        // velt_sema says of some of std's functions that what they do with an
                        // `any` throws nothing: it throws what code of the program throws that
                        // it runs. (Not of one an earlier pass found to throw.)
                        if sure {
                            for s in &mut found {
                                if matches!(s, Source::Always) {
                                    *s = Source::Getter;
                                }
                            }
                        }
                        if let Some(xs) = self.viewed_by(f) {
                            for s in &mut found {
                                if self.of_original(s) {
                                    *s = Source::Viewed(xs);
                                }
                            }
                        }
                        // (One body is every instance's of a shape: shape/mod.rs.)
                        if self.shapes && super::super::shape::shares(&f.name) {
                            let any = self.types.intern(TyKind::Error);
                            let all = self.types.intern(TyKind::Array(any));
                            for s in &mut found {
                                match s {
                                    Source::Viewed(_) => *s = Source::Viewed(all),
                                    Source::Refused(_) => *s = Source::Always,
                                    _ => {}
                                }
                            }
                        }
                        self.sources.push((Node::Fn(d), found));
                    }
                }
                Def::Adt(a) => {
                    let found = self.body(Node::Inits(d), |w| {
                        firsts(a).for_each(|e| {
                            w.stored(e);
                            w.value(e);
                        });
                    });
                    if !found.is_empty() {
                        self.sources.push((Node::Inits(d), found));
                    }
                    self.table(d, a);
                }
                Def::Global(g) => _ = self.body(Node::Inits(d), |w| w.value(&g.init)),
                _ => {}
            }
        }
        // A constructor gives the fields their first values itself.
        let ctors: FxHashMap<DefId, DefId> = (p.defs.iter().enumerate())
            .filter_map(|(i, def)| match def {
                Def::Adt(a) => {
                    let c = a.ctor?;
                    let own = |t| matches!(p.types.kind(t), TyKind::Adt(o, _) if o.0 == i as u32);
                    let its = matches!(p.def(c), Def::Fn(f) if f.self_ty.is_some_and(own));
                    its.then_some((c, DefId(i as u32)))
                }
                _ => None,
            })
            .collect();
        for (n, found) in &mut self.sources {
            if let Node::Fn(d) = n {
                found.extend(ctors.get(d).map(|&c| Source::Inits(c, None)));
            }
        }
        for imp in &p.impls {
            let Def::Interface(i) = p.def(imp.iface) else {
                continue;
            };
            for (s, &m) in imp.methods.iter().enumerate() {
                self.fixed.insert(m);
                self.tabled.insert(m);
                // With an error type of its own for each function, one that isn't async throws
                // nothing in a promise's slot: velt_sema refuses it.
                let one = p.types.one_error.is_some();
                if !quiet_call(p, m) && i.methods.get(s).is_some_and(|m| one || !m.promise) {
                    self.same(Node::Slot(imp.iface, s as u32), Node::Fn(m));
                }
            }
        }
        for (&(d, _), &made) in &p.generated {
            // (Of one that is made a value or fills a slot: any of its instances.)
            self.edge(Node::Fn(made), Node::Fn(d));
            self.fixed.extend([d, made]);
            self.instances.insert(d);
        }
    }

    /// The generator function `d` gives a generator of the class's type, whatever its result says.
    fn steps(&mut self, d: DefId, f: &hir::FnDef) {
        let args = match self.types.kind(f.ret) {
            TyKind::Adt(_, args) | TyKind::Dyn(_, args) => args.clone(),
            _ => return,
        };
        if let Some(class) = self.generators[usize::from(f.is_async)] {
            let ty = self.types.intern(TyKind::Adt(class, args));
            self.generated.push((ty, d));
        }
    }

    fn type_throws(&self, f: &hir::FnDef) -> bool {
        // (Lowering's `type_throws` says the same.)
        self.p.types.one_error.is_some() || self.says_throws(f)
    }

    fn says_throws(&self, f: &hir::FnDef) -> bool {
        (f.throws).is_some_and(|t| !matches!(self.p.types.kind(t), TyKind::Never))
    }

    /// Reads a body or a value: its sources, and the functions it makes values.
    fn body(&mut self, of: Node, read: impl FnOnce(&mut scan::Scan<'p, '_>)) -> Vec<Source> {
        let mut w = scan::Scan::new(self.p);
        w.views = Some(&self.views);
        w.never_proxies = Some(&self.never_proxies);
        w.loose_eq = self.loose_eq;
        w.known = self.known.filter(|_| self.p.types.one_error.is_some());
        w.arrays = self.traps.then_some(&self.viewed);
        w.records = Some(&self.records);
        w.walked = (self.p.types.one_error.is_some()).then(|| Walked {
            makers: self.makers,
            ..Walked::default()
        });
        read(&mut w);
        self.asks_accessors |= w.asks_accessors;
        if matches!(of, Node::Fn(d) if matches!(self.p.def(d), Def::Fn(f) if is_std(&f.name))) {
            // (std's own are views of objects, or run what a caller gives.)
            w.makes_proxy = None;
        }
        self.makes_proxy |= w.makes_proxy.is_some();
        self.any_handler |= w.makes_proxy == Some(true);
        let (made, closures, found) = (w.made, w.closures, w.found);
        self.out.plain.extend(w.addresses);
        self.walked.extend(w.walked.map(|w| (of, w)));
        for (d, targs, t) in made {
            self.made.push((t, d, Some(targs)));
        }
        for (d, t) in closures {
            let Def::Fn(f) = self.p.def(d) else { continue };
            if self.only_called(d, f, t) {
                self.out.by_name.insert(d);
                continue;
            }
            self.made.push((t, d, None));
            if f.is_async || f.is_generator {
                // What it throws is its promise's, not its type's.
                continue;
            }
            match self.types.kind(t).clone() {
                TyKind::FnPtr { params, rest, .. } => {
                    // One of a class's field may be copied to a subclass with other type
                    // arguments: its definition says which are its own.
                    let own: Vec<TyId> = (f.params.iter().skip(f.captures.len()))
                        .map(|p| p.ty)
                        .collect();
                    let t = match own == params {
                        true => t,
                        false => {
                            let throws = match self.p.types.one_error.or(f.throws) {
                                Some(t) => t,
                                None => self.types.intern(TyKind::Never),
                            };
                            self.types.intern(TyKind::FnPtr {
                                params: own,
                                ret: f.ret,
                                throws,
                                rest,
                            })
                        }
                    };
                    self.out.closures.entry(d).or_insert(t);
                }
                // A generic closure, called through a slot.
                _ => _ = self.fixed.insert(d),
            }
            self.rest_entry(d);
        }
        found
    }

    /// The rest entry closure `d`'s environment holds (`hir::FnWrapped`), which is called as a
    /// value of its own type, `(...args: unknown[]) => R`, though the program makes none.
    fn rest_entry(&mut self, d: DefId) {
        use hir::FnWrapped as W;
        let Some(W::Hidden(e) | W::HiddenLocal(_, e) | W::HiddenFn(_, _, e)) =
            self.p.fn_wrappers.get(&d)
        else {
            return;
        };
        // Each function type with its own error type: the entry throws as the closure does.
        let (Some(throws), Def::Fn(f)) = (self.p.types.one_error, self.p.def(*e)) else {
            return;
        };
        let t = self.types.intern(TyKind::FnPtr {
            params: (f.params.iter().skip(f.captures.len()))
                .map(|p| p.ty)
                .collect(),
            ret: f.ret,
            throws,
            rest: true,
        });
        self.made.push((t, *e, None));
        self.out.closures.entry(*e).or_insert(t);
    }

    /// The methods of a class's table (`d`) and those they override. With one error type for all a
    /// slot may have async functions and others that throw: it has an answer of its own, under the
    /// class that has it first ([`slot_class`]).
    fn table(&mut self, d: DefId, a: &hir::AdtDef) {
        if self.p.types.one_error.is_some() {
            for (s, &m) in a.vtable.iter().enumerate() {
                self.fixed.insert(m);
                self.tabled.insert(m);
                if !quiet_call(self.p, m) {
                    let s = s as u32;
                    self.same(Node::Slot(slot_class(self.p, d, s), s), Node::Fn(m));
                }
            }
            return;
        }
        let base = match a.base.map(|b| self.p.types.kind(b)) {
            Some(TyKind::Adt(b, _)) => match self.p.def(*b) {
                Def::Adt(b) => b.vtable.as_slice(),
                _ => &[],
            },
            _ => &[],
        };
        for (s, &m) in a.vtable.iter().enumerate() {
            self.fixed.insert(m);
            if let Some(&b) = base.get(s).filter(|&&b| b != m) {
                self.same(Node::Fn(b), Node::Fn(m));
            }
        }
    }

    /// Is `d` a method, in a program that has proxies?
    fn proxied(&self, d: DefId) -> bool {
        self.proxies && matches!(self.p.def(d), Def::Fn(f) if f.self_ty.is_some())
    }

    /// Does `n` have an answer per instance?
    fn per_instance(&self, n: Node) -> bool {
        match n {
            Node::Fn(d) => !self.fixed.contains(&d),
            Node::Inits(_) | Node::Steps(_) => true,
            _ => false,
        }
    }

    /// The function types a source throws by where the callee does by its type parameters', in
    /// the terms of the body it is in.
    fn values_of(&mut self, s: &Source) -> Vec<TyId> {
        let (n, targs) = match s {
            Source::Value(t) | Source::Viewed(t) => return vec![*t],
            // Asked for as a pointer to it, which is no value that throws.
            Source::TextOf(t) => return vec![self.types.intern(TyKind::Ptr(*t))],
            Source::Refused(t) => return vec![self.types.intern(TyKind::Shared(*t))],
            Source::Fn(d, targs) => match self.out.closures.get(d) {
                Some(&t) => return vec![self.filled(t, *d, targs)],
                None if self.instances.contains(d) => {
                    return vec![self.types.intern(TyKind::Dyn(*d, targs.clone()))]
                }
                None => (Node::Fn(*d), targs),
            },
            Source::Known(d) => return self.by.get(&Node::Fn(*d)).cloned().unwrap_or_default(),
            Source::Steps(d, targs) => (Node::Steps(*d), targs),
            Source::Inits(d, None) => {
                return self.by.get(&Node::Inits(*d)).cloned().unwrap_or_default()
            }
            Source::Inits(d, Some(targs)) => (Node::Inits(*d), targs),
            Source::Always
            | Source::Body(_)
            | Source::Promise(_)
            | Source::Getter
            | Source::Text
            | Source::Slot(..) => return vec![],
        };
        let by = self.by.get(&n).cloned().unwrap_or_default();
        let binds: Binds = targs.iter().map(|&t| Some(t)).collect();
        by.into_iter()
            .map(|t| fill(self.types, t, &binds))
            .collect()
    }

    fn filled(&mut self, t: TyId, d: DefId, targs: &[TyId]) -> TyId {
        let whole = matches!(self.p.def(d), Def::Fn(f) if f.generics as usize == targs.len());
        let binds: Binds = match whole {
            true => targs.iter().map(|&t| Some(t)).collect(),
            false => vec![],
        };
        fill(self.types, t, &binds)
    }

    /// The function types each generic function throws by, through the generic functions it calls.
    fn find_by(&mut self) {
        let sources = std::mem::take(&mut self.sources);
        let mut callers: FxHashMap<Node, Vec<usize>> = FxHashMap::default();
        for (i, (_, found)) in sources.iter().enumerate() {
            for s in found {
                match s {
                    Source::Fn(d, _) | Source::Known(d) => {
                        callers.entry(Node::Fn(*d)).or_default().push(i);
                    }
                    Source::Inits(d, _) => callers.entry(Node::Inits(*d)).or_default().push(i),
                    Source::Steps(d, _) => callers.entry(Node::Steps(*d)).or_default().push(i),
                    _ => {}
                }
            }
        }
        let mut open: Vec<usize> = (0..sources.len()).collect();
        while let Some(i) = open.pop() {
            let (n, found) = &sources[i];
            if !self.per_instance(*n) || self.yes.contains(n) {
                continue;
            }
            let mut by = self.by.get(n).cloned().unwrap_or_default();
            let before = by.len();
            for s in found {
                for t in self.values_of(s) {
                    let own = self.types.may_mention(t, Mentions::PARAM);
                    if own && may_throw(self.types, t) && !by.contains(&t) {
                        by.push(t);
                    }
                }
            }
            if by.len() > MOST {
                self.yes(*n);
                by.clear();
            }
            if by.len() != before {
                self.by.insert(*n, by);
                open.extend(callers.get(n).into_iter().flatten());
            }
        }
        self.sources = sources;
    }

    /// The functions made values that may throw.
    fn find_made(&mut self) {
        for (ty, d, targs) in std::mem::take(&mut self.made) {
            let Def::Fn(f) = self.p.def(d) else { continue };
            if f.is_async || f.is_generator || !self.type_throws(f) {
                continue;
            }
            let own = self.by.get(&Node::Fn(d)).cloned().unwrap_or_default();
            let by = match targs {
                None => own,
                Some(targs) => (own.into_iter())
                    .map(|t| self.filled(t, d, &targs))
                    .collect(),
            };
            let made = Made {
                ty,
                of: d,
                generator: false,
                throws: false,
                by,
            };
            if !self.out.made.contains(&made) {
                self.out.made.push(made);
            }
        }
        for (ty, of) in std::mem::take(&mut self.generated) {
            let by = self.by.get(&Node::Steps(of)).cloned().unwrap_or_default();
            self.out.made.push(Made {
                ty,
                of,
                generator: true,
                throws: false,
                by,
            });
        }
    }

    fn edges(&mut self) {
        self.run_by_std();
        self.held();
        for (n, found) in std::mem::take(&mut self.sources) {
            if super::ask::explains() {
                if let Node::Fn(d) | Node::Body(d) = n {
                    if let Def::Fn(f) = self.p.def(d) {
                        let of: Vec<_> = found.iter().map(|s| (s, self.values_of(s))).collect();
                        let of: Vec<_> = of
                            .iter()
                            .map(|(s, ts)| {
                                (
                                    s,
                                    ts.iter().map(|t| self.types.kind(*t)).collect::<Vec<_>>(),
                                )
                            })
                            .collect();
                        eprintln!("can_throw: {} ({d:?}) has {of:?}", f.name);
                    }
                }
            }
            for s in &found {
                match s {
                    Source::Always => self.yes(n),
                    Source::Fn(d, _) if self.out.closures.contains_key(d) => {}
                    Source::Fn(d, _) if self.instances.contains(d) => {}
                    Source::Fn(d, _) | Source::Known(d) => self.edge(Node::Fn(*d), n),
                    // A method called on a proxy may give another promise than its own.
                    Source::Body(d) if self.proxied(*d) => self.yes(n),
                    Source::Body(d) => self.edge(Node::Body(*d), n),
                    Source::Promise(v) => self.awaits.push((*v, n)),
                    Source::Getter => self.edge(Node::Getter, n),
                    Source::Text => self.edge(Node::Text, n),
                    Source::Slot(d, s) => self.edge(Node::Slot(*d, *s), n),
                    Source::Inits(d, _) => self.edge(Node::Inits(*d), n),
                    Source::Steps(d, _) => self.edge(Node::Steps(*d), n),
                    Source::Value(_)
                    | Source::Viewed(_)
                    | Source::TextOf(_)
                    | Source::Refused(_) => {}
                }
                for t in self.values_of(s) {
                    // What it throws by its type parameters is asked per instance.
                    let own = self.types.may_mention(t, Mentions::PARAM);
                    if !may_throw(self.types, t) || own && self.per_instance(n) {
                        continue;
                    }
                    let t = fill(self.types, t, &vec![]);
                    self.value(t, 0);
                    self.edge(Node::Value(t), n);
                }
            }
        }
    }

    /// Finds what makes a value of the function type `t` throw.
    pub(super) fn value(&mut self, t: TyId, chain: u32) {
        if !self.values.insert(t) {
            return;
        }
        if self.question(t) {
            return;
        }
        // What `throw(e)` of a generator gives it comes back out of it.
        let given = self.p.generator_throw && matches!(self.types.kind(t), TyKind::Adt(..));
        if chain > CHAIN || given || self.out.crosses(self.p, self.types, t) {
            return self.yes(Node::Value(t));
        }
        for i in 0..self.out.made.len() {
            let m = &self.out.made[i];
            let mut binds = vec![];
            if !alike(self.p, self.types, m.ty, t, &mut binds) {
                continue;
            }
            let by = m.by.clone();
            let of = match m.generator {
                true => Node::Steps(m.of),
                false => Node::Fn(m.of),
            };
            self.edge(of, Node::Value(t));
            for by in by {
                let by = fill(self.types, by, &binds);
                if may_throw(self.types, by) {
                    self.value(by, chain + 1);
                    self.edge(Node::Value(by), Node::Value(t));
                }
            }
        }
    }

    fn same(&mut self, a: Node, b: Node) {
        self.edge(a, b);
        self.edge(b, a);
    }

    pub(super) fn edge(&mut self, from: Node, to: Node) {
        self.then.entry(from).or_default().push(to);
    }

    pub(super) fn yes(&mut self, n: Node) {
        if self.yes.insert(n) {
            self.work.push(n);
        }
    }

    fn spread(&mut self) {
        while let Some(n) = self.work.pop() {
            for next in self.then.remove(&n).unwrap_or_default() {
                self.yes(next);
            }
        }
    }

    fn finish(mut self) -> CanThrow {
        self.out.views = (self.views.iter().flat_map(|(_, s)| s)).any(|s| match s {
            Source::Fn(d, _) => self.yes.contains(&Node::Fn(*d)),
            Source::Slot(d, k) => self.yes.contains(&Node::Slot(*d, *k)),
            _ => false,
        });
        if super::ask::explains() {
            eprintln!(
                "can_throw: accessors read through a view: {} of {:?}",
                self.out.views, self.views
            );
        }
        self.finish_traps();
        self.out.arrays = self.array_views_throw() && self.yes.contains(&Node::Getter);
        self.out.records = !self.records.is_empty() && self.yes.contains(&Node::Getter);
        self.out.texts = self.yes.contains(&Node::Text);
        for d in self.out.plain.clone() {
            self.yes.remove(&Node::Fn(d));
        }
        self.out.fns = (0..self.p.defs.len() as u32)
            .map(|i| self.yes.contains(&Node::Fn(DefId(i))))
            .collect();
        for n in &self.yes {
            match n {
                Node::Slot(d, s) => _ = self.out.slots.insert((*d, *s)),
                Node::Body(d) | Node::Steps(d) => _ = self.out.bodies.insert(*d),
                _ => {}
            }
        }
        for (n, by) in std::mem::take(&mut self.by) {
            match n {
                Node::Fn(d) => _ = self.out.by.insert(d, by),
                Node::Steps(d) if !by.is_empty() => _ = self.out.bodies.insert(d),
                _ => {}
            }
        }
        let known = self
            .values
            .iter()
            .map(|&t| (t, self.yes.contains(&Node::Value(t))));
        self.out.values.borrow_mut().extend(known);
        // One that throws nothing makes no value throw.
        let mut made = std::mem::take(&mut self.out.made);
        for m in &mut made {
            m.throws = self.yes.contains(&match m.generator {
                true => Node::Steps(m.of),
                false => Node::Fn(m.of),
            });
        }
        made.retain(|m| m.throws || !m.by.is_empty());
        self.out.made = made;
        self.out.held = self.yes.contains(&Node::Held);
        self.out
    }
}
