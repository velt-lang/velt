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
use super::{may_throw, scan, CanThrow, Made, Source, CHAIN};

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
    made: Vec<(TyId, DefId, Option<Vec<TyId>>)>,
    /// The generator functions, with the type of what each gives.
    generated: Vec<(TyId, DefId)>,
    /// The class of generators.
    generators: Option<DefId>,
    /// The types of views of objects with accessors, and what those throw.
    views: scan::Views,
    /// std's `anyLooseEq` (`Scan::loose_eq`).
    loose_eq: Option<DefId>,
    /// The array types whose values may be views of a proxy (`Scan::arrays`).
    arrays: Vec<TyId>,
    /// Does the program have std's `Proxy`?
    pub(super) proxies: bool,
    /// And a handler that may have a trap (`has_trap`)?
    trapped: bool,
    /// Does the program's own code make a proxy of a handler that is an `any`?
    pub(super) any_handler: bool,
    pub(super) makers: Makers,
    /// Who throws when the node does.
    then: FxHashMap<Node, Vec<Node>>,
    /// The function types asked about.
    values: FxHashSet<TyId>,
    pub(super) yes: FxHashSet<Node>,
    work: Vec<Node>,
}

impl<'p, 't> Solver<'p, 't> {
    pub(super) fn new(p: &'p Program, types: &'t mut TyTable) -> Self {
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
            generators: (0..p.defs.len() as u32)
                .map(DefId)
                .find(|&d| super::is_generator(p, d)),
            views: scan::views(p),
            loose_eq: (p.types.one_error)
                .and_then(|_| {
                    p.defs
                        .iter()
                        .position(|d| matches!(d, Def::Fn(f) if f.name == loose_eq))
                })
                .map(|i| DefId(i as u32)),
            arrays: vec![],
            proxies: (p.defs.iter())
                .any(|d| matches!(d, Def::Adt(a) if !a.absent && a.name == PRELUDE_PROXY)),
            trapped: false,
            any_handler: false,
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
        if traps {
            // (As array_view.rs `note_array_view`: std's own conversions make none.)
            let mut w = scan::Scan::new(p);
            for def in &p.defs {
                if let Def::Fn(f) = def {
                    if !is_std(&f.name) {
                        w.block(&f.body.block);
                    }
                }
            }
            self.arrays = w.from_any;
        }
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
                    let traps = traps && is_std(&f.name);
                    // (A module of entries may be compiled into an object of its own.)
                    let shared = (p.types.one_error.is_some())
                        .then(|| f.name.split("::").next())
                        .flatten()
                        .is_some_and(velt_common::std_hooks::prebuilt::entry_module);
                    let mut raw = vec![];
                    let mut found = self.body(Node::Fn(d), |w| {
                        w.traps = traps;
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
                    self.any_handler |= !is_std(&f.name)
                        && found.iter().any(|s| match s {
                            Source::Fn(d, _) => {
                                matches!(p.def(*d), Def::Fn(g) if g.name.starts_with(
                                velt_common::std_item!(lang_hooks_proxy, "proxyNewAny")))
                            }
                            _ => false,
                        });
                    if f.is_async || f.is_generator {
                        // Its errors are its promise's or its generator's, whose types say so.
                        self.fixed.insert(d);
                        self.yes(Node::Fn(d));
                        if !f.is_generator {
                            self.sources.push((Node::Body(d), found));
                        } else if !f.is_async {
                            self.sources.push((Node::Steps(d), found));
                            self.steps(d, f);
                        }
                    } else if self.type_throws(f) {
                        let mut found = found;
                        if f.name == STABLE_SORT {
                            found.extend(self.view_sort());
                        }
                        // velt_sema says of some of std's functions that what they do with an
                        // `any` throws nothing: it throws what code of the program throws that
                        // it runs.
                        if !self.says_throws(f) && is_std(&f.name) {
                            for s in &mut found {
                                if *s == Source::Always {
                                    *s = Source::Getter;
                                }
                            }
                        }
                        self.sources.push((Node::Fn(d), found));
                    }
                }
                Def::Adt(a) => {
                    let firsts = a.fields.iter().filter_map(|f| f.default.as_ref());
                    let firsts = firsts.chain(a.inherited_inits.iter().map(|i| &i.init));
                    let found = self.body(Node::Inits(d), |w| firsts.for_each(|e| w.value(e)));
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
            self.same(Node::Fn(d), Node::Fn(made));
            self.fixed.extend([d, made]);
        }
    }

    /// What the stable sort of an array that is a view calls instead, for the sort's own type
    /// parameters (array_view_ops.rs `view_sort_branch`): it may throw where the sort doesn't.
    fn view_sort(&mut self) -> Option<Source> {
        let hook = velt_common::std_hook!(array_view_sort);
        let sort = (self.p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == hook))?;
        let own = [0, 1].map(|i| self.types.intern(TyKind::Param(i)));
        Some(Source::Fn(DefId(sort as u32), own.to_vec()))
    }

    /// The generator function `d` gives a generator of the class's type, whatever its result says.
    fn steps(&mut self, d: DefId, f: &hir::FnDef) {
        let args = match self.types.kind(f.ret) {
            TyKind::Adt(_, args) | TyKind::Dyn(_, args) => args.clone(),
            _ => return,
        };
        if let Some(class) = self.generators {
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
    fn body(&mut self, of: Node, read: impl FnOnce(&mut scan::Scan<'_, '_>)) -> Vec<Source> {
        let mut w = scan::Scan::new(self.p);
        w.views = Some(&self.views);
        w.loose_eq = self.loose_eq;
        w.arrays = Some(&self.arrays);
        w.walked = (self.p.types.one_error.is_some()).then(|| Walked {
            makers: self.makers,
            ..Walked::default()
        });
        read(&mut w);
        let (made, closures, found) = (w.made, w.closures, w.found);
        self.out.plain.extend(w.addresses);
        self.walked.extend(w.walked.map(|w| (of, w)));
        for (d, targs, t) in made {
            self.made.push((t, d, Some(targs)));
        }
        for (d, t) in closures {
            self.made.push((t, d, None));
            let Def::Fn(f) = self.p.def(d) else { continue };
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
            Source::Value(t) => return vec![*t],
            Source::Fn(d, targs) => match self.out.closures.get(d) {
                Some(&t) => return vec![self.filled(t, *d, targs)],
                None => (Node::Fn(*d), targs),
            },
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
                    Source::Fn(d, _) => callers.entry(Node::Fn(*d)).or_default().push(i),
                    Source::Inits(d, _) => callers.entry(Node::Inits(*d)).or_default().push(i),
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

    /// The members std or lowering's own code runs for whoever asks: the getters an `any` can hold
    /// (any_threw.rs `getter_catches`) and what writes an object's text (hooks.rs). With an error
    /// type of its own for each function, what one throws ends the program.
    fn run_by_std(&mut self) {
        if self.p.types.one_error.is_none() {
            return;
        }
        self.trapped = self.proxies && self.has_trap(&[]);
        for (d, ms) in self.p.dyn_members.iter().flatten() {
            // A proxy's methods run its traps.
            let proxy = matches!(self.p.def(*d), Def::Adt(a) if a.name == PRELUDE_PROXY);
            for m in ms {
                use hir::DynMemberKind::{Getter, Setter};
                if proxy && self.trapped || matches!(m.kind, Getter | Setter) {
                    self.runs(m.def, Node::Getter);
                }
            }
        }
        let any_text =
            [hook_index::any_string, hook_index::any_concat_text].map(|h| HOOKS[h].qualified());
        for (i, def) in self.p.defs.iter().enumerate() {
            let texts = |f: &hir::FnDef| {
                let name = f.name.rsplit('.').next().unwrap_or_default();
                name == "toString" || name == "valueOf" || name.contains("toPrimitive")
            };
            if matches!(def, Def::Fn(f) if f.self_ty.is_some() && texts(f)) {
                self.runs(DefId(i as u32), Node::Text);
            }
            // An object in a list, or one with a `toPrimitive`, is written as an `any` holding it.
            if matches!(def, Def::Fn(f) if any_text.contains(&f.name)) {
                self.runs(DefId(i as u32), Node::Text);
            }
        }
    }

    /// `n` runs `d`, at whatever type arguments.
    fn runs(&mut self, d: DefId, n: Node) {
        self.edge(Node::Fn(d), n);
        for t in self.by.get(&Node::Fn(d)).cloned().unwrap_or_default() {
            let t = fill(self.types, t, &vec![]);
            if may_throw(self.types, t) {
                self.value(t, 0);
                self.edge(Node::Value(t), n);
            }
        }
    }

    fn edges(&mut self) {
        self.run_by_std();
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
                        eprintln!("can_throw: {} has {of:?}", f.name);
                    }
                }
            }
            for s in &found {
                match s {
                    Source::Always => self.yes(n),
                    Source::Fn(d, _) if self.out.closures.contains_key(d) => {}
                    Source::Fn(d, _) => self.edge(Node::Fn(*d), n),
                    // A method called on a proxy may give another promise than its own.
                    Source::Body(d) if self.proxied(*d) => self.yes(n),
                    Source::Body(d) => self.edge(Node::Body(*d), n),
                    Source::Promise(v) => self.awaits.push((*v, n)),
                    Source::Getter => self.edge(Node::Getter, n),
                    Source::Text => self.edge(Node::Text, n),
                    Source::Slot(d, s) => self.edge(Node::Slot(*d, *s), n),
                    Source::Inits(d, _) => self.edge(Node::Inits(*d), n),
                    Source::Value(_) => {}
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
    fn value(&mut self, t: TyId, chain: u32) {
        if !self.values.insert(t) {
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

    fn edge(&mut self, from: Node, to: Node) {
        self.then.entry(from).or_default().push(to);
    }

    fn yes(&mut self, n: Node) {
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

    /// [`CanThrow::held`], by the types an `any` can hold (`Program::any_held`). Of a proxy it can be
    /// any trap. Asked once `out` has its other answers.
    fn held(&mut self) -> bool {
        let p = self.p;
        let Some(held) = &p.any_held else {
            return true;
        };
        if self.proxies {
            return true;
        }
        // A method of an object literal is held in std's `ThisFn` (velt_vir this_fn.rs), which refuses
        // a `this` or an argument its function can't take.
        let this_fn = |f: &hir::FnDef| f.name.starts_with(THIS_FN);
        if (p.defs.iter().enumerate()).any(|(i, d)| {
            matches!(d, Def::Fn(f) if this_fn(f)) && self.yes.contains(&Node::Fn(DefId(i as u32)))
        }) {
            return true;
        }
        let found = held.iter().copied().find(|&t| match *self.types.kind(t) {
            TyKind::Closure(d) => self.out.throws(d) || self.out.by.contains_key(&d),
            TyKind::Adt(d, _) => (p.dyn_members.iter())
                .flat_map(|m| m.get(&d).into_iter().flatten())
                .any(|m| self.yes.contains(&Node::Fn(m.def)) || self.out.by.contains_key(&m.def)),
            _ => self.out.value(p, self.types, t),
        });
        if super::ask::explains() {
            let ty = found.map(|t| self.types.kind(t));
            eprintln!("can_throw: an `any` can hold what throws: {ty:?}");
        }
        found.is_some()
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
        // (A program pays for its reads of typed fields only where a `get` or `set` trap may throw.)
        let reads = self.trapped && self.has_trap(&["get", "set"]);
        self.out.traps = reads && self.yes.contains(&Node::Getter);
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
                Node::Body(d) => _ = self.out.bodies.insert(*d),
                _ => {}
            }
        }
        for (n, by) in std::mem::take(&mut self.by) {
            if let Node::Fn(d) = n {
                self.out.by.insert(d, by);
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
        self.out.held = self.held();
        self.out
    }
}

/// The start of the names of std's `ThisFn`'s methods, what a method of an object literal held as
/// `any` is.
const THIS_FN: &str = concat!(velt_common::std_item!(lang_this_fn, "ThisFn"), ".");

/// The functions of std that lowering calls at places of its own choosing (a function's start and
/// its ways out, a loop's version), where no error can go anywhere; and the bytes C is given of a
/// `CString`, which is asked to be no proxy first (c_call.rs).
const BARE_CALLS: &[&str] = &[
    super::super::epoch_sections::PIN,
    super::super::epoch_sections::UNPIN,
    super::super::tuple_view::VIEWS_LIVE,
    velt_common::std_hook!(view_cold),
    velt_common::std_hook!(ffi_c_string_bytes),
];

/// Does a call of `d` throw nothing by itself: is it a generator, whose errors come out of its
/// steps, or an async function, whose errors are its promise's?
fn quiet_call(p: &Program, d: DefId) -> bool {
    matches!(p.def(d), Def::Fn(f) if f.is_generator || f.is_async)
}

/// The class highest above `d` whose table has the slot `slot` of `d`'s.
pub(super) fn slot_class(p: &Program, d: DefId, slot: u32) -> DefId {
    let mut at = d;
    while let Def::Adt(a) = p.def(at) {
        let Some(TyKind::Adt(b, _)) = a.base.map(|b| p.types.kind(b)) else {
            break;
        };
        if !matches!(p.def(*b), Def::Adt(b) if (slot as usize) < b.vtable.len()) {
            break;
        }
        at = *b;
    }
    at
}

/// Is it a function of std, or one velt_sema generates into a module of it (a `writeJson`)?
pub(super) fn is_std(name: &str) -> bool {
    (name.strip_prefix("<generated>/").unwrap_or(name))
        .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
}
