//! The functions installed on the workers that the closure literals of function bodies don't show
//! (#5224): a named function (`installOnWorkers(handler)`), which the graph follows by where it
//! goes, the functions in an object that is installed (`{ fetch: handler }`), and what a call in the
//! initializer of a module variable or constant installs (`const inst = installOnWorkers(handler);`
//! that a function reads). The last two are found by the calls that install: of a function whose
//! parameter the graph shows to be installed.

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, LocalId, Stmt, StmtKind as S};
use crate::ownership::local_closures::walk::{self, Visit};

use super::gives::parts;
use super::graph::{Boundary, Graph, Node, To};
use super::holds::{captured, library_fn};
use super::reach::constructor;
use super::why::Why;
use super::{Crossing, Propagation, ValueInstall, CROSSES};

/// The program's functions installed so, and the calls that install a value.
pub(super) fn named_installs(
    cx: &Ctx,
    g: &Graph,
    p: &Propagation,
) -> (Vec<Crossing>, Vec<ValueInstall>) {
    let install = |w: &Option<Why>| w.is_some_and(|w| w.boundary == Boundary::Install);
    if !p.why.iter().any(install) {
        return (vec![], vec![]);
    }
    let mut calls: Vec<ValueInstall> = vec![];
    let mut out: Vec<Crossing> = vec![];
    let mut add = |closure: DefId, at: Span| {
        let mut known = cx.crossing_callbacks.iter().chain(&out);
        if !known.any(|x| x.installed && x.closure == closure && x.at == at) {
            out.push(Crossing {
                closure,
                at,
                label: "is installed on the workers here".to_string(),
                made_dyn: None,
                given: None,
                installed: true,
                held: None,
            });
        }
    };
    let library = |d: DefId| cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_library);
    for &(d, to) in &g.named {
        if library(d) {
            continue;
        }
        let why = match to {
            To::Node(n, site) if p.flags[n] & CROSSES != 0 => {
                p.why[n].and_then(|w| w.step(false, site))
            }
            To::Flag(CROSSES, w) => w,
            _ => None,
        };
        if let Some(w) = why.filter(|w| w.boundary == Boundary::Install) {
            add(d, w.span);
        }
    }
    for i in cx.unit_defs() {
        let d = DefId(i as u32);
        if (cx.global(d)).is_none_or(|v| cx.modules[v.module].is_std) {
            continue;
        }
        let Some(init) = initializer(cx, d) else {
            continue;
        };
        let at = installs(cx, g, p, |v| walk::expr(init, v), (None, None), &mut add);
        calls.extend(at);
    }
    for d in cx.unit_fns() {
        if let (false, Some(Def::Fn(f))) = (library(d), &cx.defs[d.0 as usize]) {
            let b = &f.body.block;
            let at = installs(
                cx,
                g,
                p,
                |v| walk::block(b, v),
                (Some(b), Some(d)),
                &mut add,
            );
            calls.extend(at);
        }
    }
    let known: FxHashSet<Span> = (cx.crossing_callbacks.iter().chain(&out))
        .filter(|x| x.installed)
        .map(|x| x.at)
        .collect();
    calls
        .iter_mut()
        .for_each(|c| c.object = !known.contains(&c.at));
    // What a package installs itself may hold what the program gave the package.
    for (n, node) in g.nodes.iter().enumerate() {
        let (Node::Lit(c), Some(w)) = (node, p.why[n]) else {
            continue;
        };
        let std = (cx.try_fn(*c)).is_none_or(|i| cx.modules[i.module].is_std);
        let crosses = p.flags[n] & CROSSES != 0 && w.boundary == Boundary::Install;
        if let (true, false, Some(Def::Fn(f))) =
            (crosses && library(*c), std, &cx.defs[c.0 as usize])
        {
            calls.push(ValueInstall {
                at: f.span,
                types: captured(f).collect(),
                object: true,
                package: Some(*c),
                given: vec![],
                through: None,
            });
        }
    }
    (out, calls)
}

/// An error names an install of the program's: one inside std (`installOnWorkers`'s own body), what
/// is known of a value of any type, says nothing to the reader.
pub(super) fn labels_in_program(cx: &mut Ctx) {
    let in_std = |cx: &Ctx, s: Span| (cx.modules.iter()).any(|m| m.is_std && m.file == s.file);
    let installs = (cx.crossing_callbacks.iter())
        .filter(|x| x.installed)
        .map(|x| x.at);
    let first = (cx.value_installs.iter().map(|x| x.at).chain(installs))
        .filter(|&s| !in_std(cx, s))
        .min_by_key(|s| (s.file.0, s.lo));
    let Some(first) = first else { return };
    let mut list = std::mem::take(&mut cx.crossing_callbacks);
    for x in list.iter_mut().filter(|x| x.installed) {
        if in_std(cx, x.at) {
            x.at = first;
        }
    }
    cx.crossing_callbacks = list;
}

/// Adds the functions given to the installing calls that `code` walks over, in function body `body`
/// of `by` (none: in an initializer), with where they are installed; the calls.
fn installs(
    cx: &Ctx,
    g: &Graph,
    p: &Propagation,
    code: impl FnOnce(&mut Calls),
    (body, by): (Option<&Block>, Option<DefId>),
    add: &mut impl FnMut(DefId, Span),
) -> Vec<ValueInstall> {
    let mut calls = Calls {
        cx,
        g,
        p,
        at: vec![],
    };
    code(&mut calls);
    let value = |(at, args, through): &(Span, Vec<Expr>, Through)| {
        let mut types = vec![];
        let lets = body.map(|b| Lets::of(cx, b)).unwrap_or_default();
        for a in args {
            parts(a, &mut |x| {
                if !lets.names_fn(cx, x) {
                    types.push(x.ty);
                }
            });
        }
        ValueInstall {
            at: *at,
            types,
            object: true,
            package: None,
            given: args.iter().map(|a| (by, a.clone())).collect(),
            through: *through,
        }
    };
    let made = calls.at.iter().map(value).collect();
    for (at, args, _) in calls.at {
        let mut fns = Fns {
            cx,
            out: vec![],
            seen: FxHashSet::default(),
        };
        fns.values(&args, body);
        fns.out.into_iter().for_each(|f| add(f, at));
    }
    made
}

/// The initializer of module variable or constant `d`.
pub(super) fn initializer<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a Expr> {
    match &cx.defs[d.0 as usize] {
        Some(Def::Global(g)) => Some(&g.init),
        _ => cx.global(d)?.init.as_ref(),
    }
}

/// The program's function that installs what it is given as a parameter ([`ValueInstall`]).
type Through = Option<(DefId, LocalId)>;

/// The calls given an argument that is installed, with those arguments.
struct Calls<'a, 'm> {
    cx: &'a Ctx<'m>,
    g: &'a Graph,
    p: &'a Propagation,
    at: Vec<(Span, Vec<Expr>, Through)>,
}

impl Visit for Calls<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call {
            callee: Callee::Def(f, _),
            args,
        } = &e.kind
        else {
            return;
        };
        let Some(Some(Def::Fn(def))) = self.cx.defs.get(f.0 as usize) else {
            return;
        };
        for (q, a) in def.params.iter().zip(args) {
            let why = (self.g.ids.get(&Node::Local(*f, q.local)))
                .filter(|&&n| self.p.flags[n] & CROSSES != 0)
                .and_then(|&n| self.p.why[n]);
            if let Some(w) = why.filter(|w| w.boundary == Boundary::Install) {
                // Where a function of the program installs what it is given.
                let at = if w.library { e.span } else { w.span };
                let through = (!super::holds::library_fn(self.cx, *f)).then_some((*f, q.local));
                self.at.push((at, vec![a.clone()], through));
            }
        }
    }
}

/// The program's functions a value is or holds: those its expression makes or names, those the
/// variables and constants it names were given, and those a function it calls returns
/// (`installOnWorkers(handler(config))`). What a call is given is not looked at: `map`'s callback is
/// no part of the array it returns.
struct Fns<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: Vec<DefId>,
    seen: FxHashSet<DefId>,
}

impl Fns<'_, '_> {
    /// Those of `values`, expressions of function body `body` (none: of an initializer).
    fn values(&mut self, values: &[Expr], body: Option<&Block>) {
        let mut lets = body.map(|b| Lets::of(self.cx, b)).unwrap_or_default();
        values.iter().for_each(|e| self.value(e, &mut lets));
    }

    fn value(&mut self, e: &Expr, lets: &mut Lets) {
        let cx = self.cx;
        match &e.kind {
            E::Closure(k) | E::FnRef(k, _) => self.out.push(*k),
            E::Global(d) => {
                if let (true, Some(init)) = (self.seen.insert(*d), initializer(cx, *d)) {
                    self.values(std::slice::from_ref(init), None);
                }
            }
            E::Local(l, _) => {
                while let Some(k) = lets.made.iter().position(|(x, _)| x == l) {
                    let (_, init) = lets.made.swap_remove(k);
                    self.value(&init, lets);
                }
            }
            E::Call {
                callee: Callee::Def(f, _),
                ..
            } => {
                let std = (cx.try_fn(*f)).is_none_or(|i| cx.modules[i.module].is_std);
                if let (false, true, Some(Def::Fn(def))) =
                    (std, self.seen.insert(*f), &cx.defs[f.0 as usize])
                {
                    let b = &def.body.block;
                    let mut r = Returned(vec![]);
                    walk::block(b, &mut r);
                    r.0.extend(b.value.as_deref().cloned());
                    self.values(&r.0, Some(b));
                }
            }
            E::Block(b) => {
                if let Some(v) = &b.value {
                    self.value(v, lets);
                }
            }
            _ => walk::children(e, &mut |x| self.value(x, lets)),
        }
    }
}

/// The values a function body returns.
pub(super) struct Returned(pub(super) Vec<Expr>);

impl Visit for Returned {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Return(Some(e)) = &s.kind {
            self.0.push(e.clone());
        }
    }
}

/// What the variables of a function body are declared with, and those assigned later.
#[derive(Default)]
pub(super) struct Lets {
    made: Vec<(LocalId, Expr)>,
    assigned: Vec<LocalId>,
    closures: Vec<DefId>,
}

impl Lets {
    /// Those of body `b`, what its closures assign (`xs.forEach((x) => { g = x; })`) counted.
    pub(super) fn of(cx: &Ctx, b: &Block) -> Lets {
        let mut lets = Lets::default();
        walk::block(b, &mut lets);
        for k in std::mem::take(&mut lets.closures) {
            if let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] {
                if !f.captures.is_empty() {
                    let inner = Lets::of(cx, &f.body.block).assigned;
                    let given = f.captures.iter().filter(|c| inner.contains(&c.inner));
                    lets.assigned.extend(given.map(|c| c.outer));
                }
            }
        }
        lets
    }

    /// What variable `l` holds, when it is declared once and never assigned.
    pub(super) fn only(&self, l: LocalId) -> Option<&Expr> {
        let mut made = self.made.iter().filter(|(x, _)| *x == l);
        match (made.next(), made.next()) {
            (Some((_, init)), None) if !self.assigned.contains(&l) => Some(init),
            _ => None,
        }
    }

    /// Is `e` a function known by where it is written: a literal, a declared function, or a
    /// variable or constant that only ever holds one?
    fn names_fn(&self, cx: &Ctx, e: &Expr) -> bool {
        match &e.kind {
            E::Closure(_) | E::FnRef(..) => true,
            E::Local(l, _) => {
                let mut made = self.made.iter().filter(|(x, _)| x == l);
                match (made.next(), made.next()) {
                    (Some((_, init)), None) => {
                        !self.assigned.contains(l)
                            && !matches!(&init.kind, E::Local(x, _) if x == l)
                            && self.names_fn(cx, init)
                    }
                    _ => false,
                }
            }
            E::Global(d) if cx.global(*d).is_some_and(|g| !g.mutable) => {
                initializer(cx, *d).is_some_and(|x| matches!(x.kind, E::Closure(_) | E::FnRef(..)))
            }
            _ => false,
        }
    }
}

impl Visit for Lets {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
            ..
        } = &s.kind
        {
            self.made.push((*local, e.clone()));
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.assigned.push(l);
            }
        }
        if let E::Closure(k) = e.kind {
            self.closures.push(k);
        }
    }
}

/// The functions of packages that may install a value on the workers: those that call
/// `installOnWorkers`, and those that name one of these.
pub(super) fn installers(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    let mut uses: Vec<(DefId, Vec<DefId>)> = vec![];
    for d in cx.unit_fns() {
        let info = cx.fn_info(d);
        if !library_fn(cx, d) || cx.modules[info.module].is_std {
            continue;
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut named = Named { cx, out: vec![] };
            walk::block(&f.body.block, &mut named);
            let installs = |&g: &DefId| {
                cx.try_fn(g)
                    .is_some_and(|i| i.name == "std/task/install::installOnWorkers")
            };
            if named.out.iter().any(installs) {
                out.insert(d);
            }
            uses.push((d, named.out));
        }
    }
    loop {
        let before = out.len();
        for (d, named) in &uses {
            if named.iter().any(|g| out.contains(g)) {
                out.insert(*d);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The functions a body names or makes.
struct Named<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: Vec<DefId>,
}

impl Visit for Named<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Def(d, _),
                ..
            }
            | E::Closure(d)
            | E::FnRef(d, _) => self.out.push(*d),
            E::New { def, .. } => self.out.extend(constructor(self.cx, *def)),
            _ => {}
        }
    }
}
