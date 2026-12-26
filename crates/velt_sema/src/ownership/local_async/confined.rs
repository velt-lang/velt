//! The program's functions that are seen never to get to a worker (#5224), whatever their type says
//! ([`super::holds`]): `const res = await compress()(handler)(request);` calls the handler where it
//! is, and a `serve(options, app.handler())` elsewhere installs another function of that type.
//!
//! A function value is followed from the body that makes it: into the variables of it, the
//! closures that capture those, the program's functions given one, and the objects a call beside
//! one may put it in. It is confined unless it gets to an install, to a module variable, to who
//! calls the function that makes it, or to code this doesn't follow. What a library keeps of what it
//! is given is in the library's module variables, which `super::holds` still asks about.

use std::cell::RefCell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId, TyId, TyKind,
};
use crate::ownership::local_closures::walk;

use super::body_parts::{mentions, Mentions};
use super::changes::Memo;
use super::held_types::held_types;
use super::holds::library_fn;
use super::module_installs::installers;
use super::reach::{constructor, open};
use super::shares::{args_mentions, call_mentions, locals_of, BodyVars, Else};
use super::targets::{self, Literals, Read};
use super::types;

/// How many times a body is read for one function: more, and it is not known to be confined.
const MAX_READS: usize = 400;

/// Where a function of the program is seen to get.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Gets {
    /// Maybe to a worker.
    Anywhere,
    /// To code of a library, which may keep it in a module variable, but to no install.
    Library,
    /// Only to the program's own code, and to no install.
    Nowhere,
}

/// How a value gets out of the body it is made in.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Leaves {
    /// Not at all: it gets to no install and to nothing that outlives the call.
    Not,
    /// Only as what the body returns.
    Returned,
    /// Some other way, or one this doesn't follow.
    Otherwise,
}

/// What the program's confined functions are found with.
pub(super) struct Confined {
    lits: Rc<Literals>,
    /// The calls that install a value on the workers.
    installs: FxHashSet<Span>,
    /// The types of the parameters of std's closures.
    std_closures: FxHashSet<Vec<TyId>>,
    /// The function whose body makes each closure.
    pub(super) parents: FxHashMap<DefId, DefId>,
    /// The packages' functions that may install, and those of their packages that keep functions.
    installers: FxHashSet<DefId>,
    packages: FxHashSet<Option<String>>,
    known: RefCell<FxHashMap<DefId, Gets>>,
    /// What was found of the program, whichever function is followed.
    facts: RefCell<Facts>,
}

#[derive(Default)]
pub(super) struct Facts {
    pub(super) bodies: FxHashMap<DefId, Option<Rc<BodyVars>>>,
    /// Whether a function of the program may put or return what something else has
    /// (`shares.rs`), what it captured counted or not.
    pub(super) touching: FxHashMap<(DefId, bool), Else>,
    /// Whether a value of a type may hold a function.
    holds: FxHashMap<TyId, bool>,
    /// The function types a value of a type may hold.
    fns: FxHashMap<TyId, Rc<Vec<TyId>>>,
    memo: Memo,
}

impl Facts {
    /// May a value of type `t` hold a function?
    pub(super) fn holds(&mut self, cx: &mut Ctx, t: TyId) -> bool {
        if let Some(&r) = self.holds.get(&t) {
            return r;
        }
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        let mut work = vec![t];
        while let Some(x) = work.pop() {
            if self.holds.get(&x) == Some(&false) || !seen.insert(x) {
                continue;
            }
            let found = self.holds.contains_key(&x)
                || open(cx, x)
                || matches!(
                    cx.ty.kind(x),
                    TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..)
                );
            if found {
                self.holds.insert(t, true);
                return true;
            }
            match cx.ty.kind(x).clone() {
                // What it holds may be behind a handle its fields don't show (a `WeakMap`, a
                // generator).
                TyKind::Adt(d, args) => {
                    work.extend(types::adt_parts(cx, d, &args));
                    work.extend(args);
                }
                k => work.extend(crate::types::contents(&k)),
            }
        }
        // None of what it may hold does either.
        self.holds.extend(seen.into_iter().map(|x| (x, false)));
        false
    }

    /// The function types a value of type `t` may hold.
    fn fns(&mut self, cx: &mut Ctx, t: TyId) -> Rc<Vec<TyId>> {
        if let Some(r) = self.fns.get(&t) {
            return r.clone();
        }
        let held = held_types(cx, t, &mut self.memo);
        let mut fns: Vec<TyId> = (held.types.iter().copied())
            .filter(|&t| matches!(cx.ty.kind(t), TyKind::FnPtr { .. }))
            .collect();
        fns.sort_unstable_by_key(|t| t.0);
        let r = Rc::new(fns);
        self.fns.insert(t, r.clone());
        r
    }
}

impl Confined {
    pub(super) fn new(cx: &mut Ctx, lits: Rc<Literals>, spans: &[Span]) -> Confined {
        let installers = installers(cx);
        let mut facts = Facts::default();
        let mut packages = FxHashSet::default();
        for i in cx.unit_defs() {
            // A package that keeps functions in a module variable may install one later.
            let g = cx.global(DefId(i as u32)).filter(|g| {
                cx.scopes[g.module].is_library && !cx.scopes[g.module].is_std && g.stored
            });
            let Some((ty, module)) = g.map(|g| (g.ty, g.module)) else {
                continue;
            };
            if facts.holds(cx, ty) {
                packages.insert(cx.modules[module].package.clone());
            }
        }
        packages.retain(|p| {
            (installers.iter().filter_map(|&d| cx.try_fn(d)))
                .any(|f| cx.modules[f.module].package == *p)
        });
        let parents = lits.made_in.clone();
        let mut std_closures = FxHashSet::default();
        for d in parents.keys() {
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                if (cx.try_fn(*d)).is_some_and(|i| cx.modules[i.module].is_std) {
                    let own = f.params.iter().skip(f.captures.len());
                    std_closures.insert(own.map(|p| p.ty).collect());
                }
            }
        }
        Confined {
            lits,
            std_closures,
            installs: spans.iter().copied().collect(),
            parents,
            installers,
            packages,
            known: RefCell::default(),
            facts: RefCell::new(facts),
        }
    }

    /// Where function `g` of the program gets.
    pub(super) fn gets(&self, cx: &mut Ctx, g: DefId) -> Gets {
        if let Some(&known) = self.known.borrow().get(&g) {
            return known;
        }
        let known = self.follow(cx, g);
        self.known.borrow_mut().insert(g, known);
        known
    }

    fn follow(&self, cx: &mut Ctx, g: DefId) -> Gets {
        let Some(&maker) = self.parents.get(&g) else {
            return Gets::Anywhere;
        };
        let flow = self.flow(cx, Followed::Function(g), maker);
        match (flow.escapes || flow.out, flow.library) {
            (true, _) => Gets::Anywhere,
            (_, true) => Gets::Library,
            _ => Gets::Nowhere,
        }
    }

    /// How function `g` leaves the body that makes it.
    pub(super) fn leaves(&self, cx: &mut Ctx, g: DefId) -> Leaves {
        match self.parents.get(&g) {
            Some(&maker) => self.flow(cx, Followed::Function(g), maker).leaves(),
            None => Leaves::Otherwise,
        }
    }

    /// How what the call at `at` in body `d` gives leaves that body.
    pub(super) fn result_leaves(&self, cx: &mut Ctx, d: DefId, at: Span) -> Leaves {
        self.flow(cx, Followed::Result(d, at), d).leaves()
    }

    /// Follows `what`, made in body `maker`.
    fn flow(&self, cx: &mut Ctx, what: Followed, maker: DefId) -> Flow<'_> {
        let mut flow = Flow {
            of: self,
            what,
            home: maker,
            out: false,
            tracked: FxHashSet::default(),
            entered: FxHashSet::default(),
            unknown: FxHashSet::default(),
            work: vec![],
            queued: FxHashSet::default(),
            read: FxHashSet::default(),
            returned: vec![],
            puts: false,
            facts: self.facts.take(),
            library: false,
            escapes: false,
        };
        flow.maker(maker);
        let mut reads = 0;
        while let Some(d) = flow.work.pop() {
            flow.queued.remove(&d);
            reads += 1;
            if flow.escapes || reads > MAX_READS {
                flow.escapes = true;
                break;
            }
            flow.read(cx, d);
        }
        self.facts.replace(std::mem::take(&mut flow.facts));
        flow
    }
}

/// What a [`Flow`] follows, `g` in its comments.
#[derive(Clone, Copy)]
enum Followed {
    Function(DefId),
    /// What the call at the span in the body gives.
    Result(DefId, Span),
}

/// Where the values that may hold `g` get.
struct Flow<'a> {
    of: &'a Confined,
    what: Followed,
    /// The body that makes it.
    home: DefId,
    /// That body returns it.
    out: bool,
    /// The variables that may hold one, by body.
    tracked: FxHashSet<(DefId, LocalId)>,
    /// The program's functions given one: what they return is followed at the calls.
    entered: FxHashSet<DefId>,
    /// The bodies whose calls are not followed: what they return gets anywhere.
    unknown: FxHashSet<DefId>,
    work: Vec<DefId>,
    /// Those in `work`: each once.
    queued: FxHashSet<DefId>,
    /// The bodies read so far.
    read: FxHashSet<DefId>,
    /// What the functions that hold `g` return, of those that may return a value that does.
    returned: Vec<TyId>,
    /// One of them may put `g` in what it is given.
    puts: bool,
    facts: Facts,
    /// A library's function was given it.
    library: bool,
    escapes: bool,
}

/// What a promise of type `t` resolves with; any other type itself.
pub(super) fn settled(cx: &Ctx, t: TyId) -> TyId {
    match cx.ty.kind(t) {
        TyKind::Promise(v, _) => *v,
        _ => t,
    }
}

impl Flow<'_> {
    fn leaves(&self) -> Leaves {
        match (self.escapes || self.library, self.out) {
            (true, _) => Leaves::Otherwise,
            (_, true) => Leaves::Returned,
            _ => Leaves::Not,
        }
    }

    fn is(&self, k: DefId) -> bool {
        matches!(self.what, Followed::Function(g) if g == k)
    }

    /// Body `d` is to be read, again if it was.
    fn queue(&mut self, d: DefId) {
        if self.queued.insert(d) {
            self.work.push(d);
        }
    }

    /// Something every body asks changed.
    fn again(&mut self) {
        let mut read: Vec<DefId> = self.read.iter().copied().collect();
        read.sort_unstable_by_key(|d| d.0);
        read.into_iter().for_each(|d| self.queue(d));
    }

    /// The body `d`, whose callers are not followed, makes or shares a value that may hold `g`.
    fn maker(&mut self, d: DefId) {
        self.unknown.insert(d);
        self.queue(d);
    }

    /// May a value of type `t` hold a function?
    fn holds(&mut self, cx: &mut Ctx, t: TyId) -> bool {
        self.facts.holds(cx, t)
    }

    fn local_holds(&mut self, cx: &mut Ctx, f: &FnDef, l: LocalId) -> bool {
        self.holds(cx, f.body.locals[l.0 as usize].ty)
    }

    /// May `e`, an expression of body `d`, be or hold `g`?
    fn carries(&mut self, cx: &mut Ctx, d: DefId, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) | E::ConstArray(_) | E::Global(_) => false,
            E::FnRef(k, _) => self.is(*k),
            E::Closure(k) => self.is(*k) || self.captured(cx, *k),
            E::Local(l, _) => self.tracked.contains(&(d, *l)),
            _ if !self.holds(cx, e.ty) => false,
            E::Call { .. } if matches!(self.what, Followed::Result(b, at) if b == d && at == e.span) => {
                true
            }
            // What `next(value)` gives a generator.
            E::Call {
                callee: Callee::Intrinsic(I::Yield),
                ..
            } => true,
            E::Block(b) => b.value.as_deref().is_some_and(|v| self.carries(cx, d, v)),
            // Not given it: what it returns holds `g` when such a function returns it.
            E::Call {
                callee: Callee::Indirect(f),
                args,
            } if !args.iter().any(|a| self.carries(cx, d, a)) => {
                // `compress()(other)` returns none of what `compress()(g)` did.
                if let Some(fns) = self.written(cx, d, f) {
                    if !self.carries(cx, d, f) && !fns.iter().any(|&k| self.captured(cx, k)) {
                        return false;
                    }
                }
                let t = settled(cx, e.ty);
                (self.returned.iter()).any(|&r| super::passed::related(cx, r, t, 0))
            }
            _ => {
                let mut any = false;
                walk::children(e, &mut |x| any = any || self.carries(cx, d, x));
                any
            }
        }
    }

    /// Did closure `k` capture a variable that may hold `g`?
    fn captured(&self, cx: &Ctx, k: DefId) -> bool {
        match &cx.defs[k.0 as usize] {
            Some(Def::Fn(f)) => (f.captures.iter()).any(|c| self.tracked.contains(&(k, c.inner))),
            _ => true,
        }
    }

    fn body(&mut self, cx: &mut Ctx, d: DefId) -> Option<Rc<BodyVars>> {
        let lits = self.of.lits.clone();
        self.facts.body(cx, &lits, d)
    }

    /// `g` is put in an object `e` may have too.
    fn kept_by(&mut self, e: Else) {
        self.library |= e == Else::Library;
        self.escapes |= e == Else::Anyone;
    }

    fn track(&mut self, cx: &mut Ctx, d: DefId, l: LocalId) {
        let Some(b) = self.body(cx, d) else {
            self.escapes = true;
            return;
        };
        if self.tracked.contains(&(d, l)) || !self.local_holds(cx, &b.f, l) {
            return;
        }
        // An object the caller of a body has too: that call is not followed.
        let own = b.f.captures.len();
        let param = b.f.params.iter().skip(own).any(|p| p.local == l);
        if param && !self.entered.contains(&d) {
            self.escapes = true;
            return;
        }
        self.tracked.insert((d, l));
        self.queue(d);
    }

    /// `g` may be put in what variable `l` of body `d` holds: it is there for each variable that
    /// may hold the same object.
    fn put(&mut self, cx: &mut Ctx, d: DefId, l: LocalId) {
        let Some(b) = self.body(cx, d) else {
            self.escapes = true;
            return;
        };
        if !self.local_holds(cx, &b.f, l) {
            return;
        }
        let group = b.groups[&l];
        self.kept_by(b.shared(l));
        let all: Vec<LocalId> = (b.groups.iter())
            .filter(|x| *x.1 == group)
            .map(|x| *x.0)
            .collect();
        for l in all {
            let new = !self.tracked.contains(&(d, l));
            self.track(cx, d, l);
            let own = b.f.captures.len();
            if !self.puts && b.f.params.iter().skip(own).any(|p| p.local == l) {
                // The calls read so far may have got it so.
                self.puts = true;
                self.again();
            }
            if self.escapes {
                return;
            }
            let outer = (b.f.captures.iter()).find(|c| c.inner == l);
            if let (true, Some(c)) = (new, outer) {
                let Some(&p) = self.of.parents.get(&d) else {
                    self.escapes = true;
                    return;
                };
                self.unknown.insert(p);
                self.put(cx, p, c.outer);
            }
        }
    }

    /// The program's function `d` holds `g`, or is given it: its calls are followed.
    fn enter(&mut self, d: DefId) {
        if self.entered.insert(d) {
            self.queue(d);
        }
    }

    /// The program's function `d` is given what may hold `g`: as its parameters `at` alone, or as
    /// any of them.
    fn given(&mut self, cx: &mut Ctx, d: DefId, at: Option<&[usize]>) {
        self.enter(d);
        let Some(b) = self.body(cx, d) else {
            self.escapes = true;
            return;
        };
        for (i, p) in b.f.params.iter().skip(b.f.captures.len()).enumerate() {
            if at.is_none_or(|at| at.contains(&i)) {
                self.track(cx, d, p.local);
            }
        }
    }

    fn read(&mut self, cx: &mut Ctx, d: DefId) {
        let Some(b) = self.body(cx, d) else {
            self.escapes = true;
            return;
        };
        self.read.insert(d);
        let p = &b.parts;
        for &k in &p.closures {
            let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] else {
                continue;
            };
            let held: Vec<LocalId> = (f.captures.iter())
                .filter(|c| self.tracked.contains(&(d, c.outer)))
                .map(|c| c.inner)
                .collect();
            for l in &held {
                self.track(cx, k, *l);
            }
            // It may put what it holds in what it is given.
            if self.captured(cx, k) {
                self.enter(k);
            }
        }
        for (locals, e) in &p.binds {
            if self.carries(cx, d, e) {
                locals.iter().for_each(|&l| self.track(cx, d, l));
            }
        }
        for (place, value) in &p.assigns {
            if self.carries(cx, d, value) {
                match place.kind {
                    E::Local(l, _) => self.put(cx, d, l),
                    E::Field { ref base, .. } | E::Index { ref base, .. }
                        if types::fn_like(cx, base.ty) =>
                    {
                        self.escapes = true
                    }
                    _ => self.put_all(cx, d, &mentions(place)),
                }
            }
        }
        let mut kept = false;
        for c in &p.calls {
            kept |= self.call(cx, d, c);
        }
        if kept {
            // What a library's function throws may hold what it was given; one of the program's
            // that throws what holds `g` is not followed.
            p.caught.iter().for_each(|&l| self.track(cx, d, l));
        }
        for x in &p.thrown {
            self.escapes |= self.carries(cx, d, x);
        }
        if !self.holds(cx, b.f.ret) {
            return;
        }
        let last = b.f.body.block.value.as_deref();
        let out = (p.leaves.iter().chain(last)).any(|x| self.carries(cx, d, x));
        match d == self.home {
            true => self.out |= out,
            false => self.escapes |= out && self.unknown.contains(&d),
        }
        let ret = settled(cx, b.f.ret);
        if out && !self.returned.contains(&ret) {
            self.returned.push(ret);
            self.again();
        }
    }

    /// `g` may be put in what an expression that names `m` holds.
    fn put_all(&mut self, cx: &mut Ctx, d: DefId, m: &Mentions) {
        let e = self.facts.named(cx, m);
        self.kept_by(e);
        let Some(b) = self.body(cx, d) else {
            self.escapes = true;
            return;
        };
        for l in locals_of(cx, m) {
            if self.escapes {
                return;
            }
            if !types::fn_like(cx, b.f.body.locals[l.0 as usize].ty) {
                self.put(cx, d, l);
            }
        }
    }

    /// The call `c` of body `d`, when it is given, or runs, what may hold `g`: is it given it, and
    /// not to the program's code alone?
    fn call(&mut self, cx: &mut Ctx, d: DefId, c: &Expr) -> bool {
        let (callee, args) = match &c.kind {
            E::Call { callee, args } => (Some(callee), args),
            E::New { args, .. } => (None, args),
            _ => return false,
        };
        let given = args.iter().any(|a| self.carries(cx, d, a));
        let run = matches!(callee, Some(Callee::Indirect(f)) if self.carries(cx, d, f));
        if !given && !run {
            return false;
        }
        if self.of.installs.contains(&c.span) {
            self.escapes = true;
        }
        let written = match callee {
            Some(Callee::Indirect(f)) => self.written(cx, d, f),
            _ => None,
        };
        // What a function the code says keeps `g` in is among what it captured: `compress()`, in
        // `compress()(g)`, was called without it.
        let m = match written {
            Some(_) => args_mentions(args),
            None => call_mentions(c),
        };
        if given || self.puts {
            self.put_all(cx, d, &m);
        }
        if !given || self.escapes {
            return false;
        }
        let at: Vec<usize> = (0..args.len())
            .filter(|&i| self.carries(cx, d, &args[i]))
            .collect();
        // Whoever is called may call the functions beside it with it.
        for k in m.closures {
            self.given(cx, k, None);
        }
        for k in m.fns {
            self.runs(cx, k, true, None);
        }
        // A property of a function (`Object.assign(f, { g })`).
        let open_at = |cx: &Ctx, i: usize| match callee {
            Some(Callee::Def(k, _)) if library_fn(cx, *k) => (cx.try_fn(*k))
                .and_then(|f| f.params.get(i))
                .is_some_and(|p| open(cx, super::values::strip(cx, p.ty))),
            Some(Callee::Intrinsic(_)) => true,
            _ => false,
        };
        let props = (args.iter().enumerate())
            .any(|(i, a)| !at.contains(&i) && types::fn_like(cx, a.ty) && open_at(cx, i));
        self.escapes |= props;
        let followed = matches!(callee, Some(Callee::Def(k, _)) if !library_fn(cx, *k));
        if !followed {
            self.beside(cx, args, &at);
        }
        match callee {
            None => {
                if let E::New { def, .. } = c.kind {
                    if let Some(k) = constructor(cx, def) {
                        // The object made comes first.
                        let at: Vec<usize> = at.iter().map(|i| i + 1).collect();
                        self.runs(cx, k, true, Some(&at));
                    }
                }
            }
            Some(Callee::Def(k, _)) => self.runs(cx, *k, true, Some(&at)),
            Some(Callee::Intrinsic(i)) => {
                self.escapes |= matches!(i, I::AnyCall | I::AnyApply | I::AnyApplyThis)
            }
            // What `compress()` returns, in `compress()(handler)`, and no other of its type.
            Some(Callee::Indirect(_)) if written.is_some() => {
                for k in written.into_iter().flatten() {
                    self.runs(cx, k, false, Some(&at));
                }
            }
            Some(Callee::Indirect(f)) => match cx.ty.kind(f.ty).clone() {
                TyKind::FnPtr { params, ret, .. } => {
                    // One a library made.
                    self.library |= (self.of.std_closures.iter()).any(|ps| {
                        super::values::fits(cx, ps, &params, false, false)
                            && at
                                .iter()
                                .any(|&i| ps.get(i).is_some_and(|&p| !types::mentions_param(cx, p)))
                    });
                    let lits = self.of.lits.clone();
                    for k in targets::program_values(cx, &lits, &params, Read::Typed) {
                        if targets::returns(cx, k, ret) {
                            self.runs(cx, k, false, Some(&at));
                        }
                    }
                }
                _ => self.escapes = true,
            },
            Some(slot) => {
                let recv = args.first().map(|a| a.ty);
                match targets::targets_for(cx, &self.of.lits, slot, recv) {
                    Some(t) => t
                        .into_iter()
                        .for_each(|(k, _)| self.runs(cx, k, true, None)),
                    None => self.escapes = true,
                }
            }
        }
        !followed && !matches!(callee, Some(Callee::Indirect(_)))
    }

    /// The functions that `f`, called in body `d`, may be, when the code says them.
    fn written(&mut self, cx: &mut Ctx, d: DefId, f: &Expr) -> Option<Vec<DefId>> {
        let b = self.body(cx, d)?;
        super::traced::fns_of(cx, f, &b.f.body.block)
    }

    /// A call this doesn't follow into is given `g` as the arguments `at` of `args`: it may give it
    /// to the functions beside it, and to those an object beside it holds that take such a value.
    fn beside(&mut self, cx: &mut Ctx, args: &[Expr], at: &[usize]) {
        let mut passed: Vec<TyId> = vec![];
        for &i in at {
            passed.push(args[i].ty);
            // What a function takes and returns isn't given with it.
            if !types::fn_like(cx, args[i].ty) {
                passed.extend(crate::types::contents(cx.ty.kind(args[i].ty)));
            }
        }
        let mut wants: Vec<Vec<TyId>> = vec![];
        for (i, a) in args.iter().enumerate() {
            // One written here is entered above.
            if matches!(a.kind, E::Closure(_) | E::FnRef(..)) {
                continue;
            }
            let alone = types::fn_like(cx, a.ty) && at.iter().any(|&j| j != i);
            for &f in self.facts.fns(cx, a.ty).iter() {
                let TyKind::FnPtr { params, .. } = cx.ty.kind(f) else {
                    continue;
                };
                let takes =
                    |&p: &TyId| (passed.iter()).any(|&t| super::passed::related(cx, p, t, 0));
                if (alone || params.iter().any(takes)) && !wants.contains(params) {
                    wants.push(params.clone());
                }
            }
        }
        let lits = self.of.lits.clone();
        for want in wants {
            for k in targets::program_values(cx, &lits, &want, Read::Typed) {
                self.runs(cx, k, false, None);
            }
        }
    }

    /// Function `k` is called with what may hold `g`, as its parameters `at` alone or as any; by
    /// name (`named`), so that a package that installs may keep it for that.
    fn runs(&mut self, cx: &mut Ctx, k: DefId, named: bool, at: Option<&[usize]>) {
        if !library_fn(cx, k) {
            return self.given(cx, k, at);
        }
        let Some(f) = cx.try_fn(k) else {
            self.library = true;
            return;
        };
        // What a type parameter of std's takes stays in the container the caller has
        // (`super::gives::handed_std`).
        let stays = |i: &usize| {
            let p = f.params.get(*i).map(|p| p.ty);
            p.is_some_and(|p| types::mentions_param(cx, p))
        };
        let is_std = cx.modules[f.module].is_std;
        self.library |= !(is_std && at.is_some_and(|at| at.iter().all(stays)));
        let module = &cx.modules[f.module];
        self.escapes |= match module.is_std {
            true => f.name.starts_with("std/task/install::"),
            false => {
                self.of.installers.contains(&k)
                    || named && self.of.packages.contains(&module.package)
            }
        };
    }
}
