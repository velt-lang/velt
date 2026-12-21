//! E2 (#5224): the app's module state changes after a value is installed on the workers. Each
//! worker copies the program's module state at the install (velt/task `installOnWorkers`), so a
//! change made later, by `main` or by anything it starts, is never seen by the code that runs on
//! the workers: Node, with one copy for the process, would see it. Such a change to a variable
//! that code installed on the workers reads is an error, with E1's ways out
//! (`super::worker_writes`).
//!
//! What runs before the install is known only for the straight line that leads to it: the
//! entry's statements before the one that reaches the install, through a chain of functions each
//! called once, from a statement of its caller, and taken as a value nowhere; the top-level
//! statements of imported modules, which run before the entry; and the functions only that code
//! calls, but for async ones it starts without awaiting them in the call's statement
//! (`const p = setup();` then the install, then `await p`): such a call returns at the callee's
//! first `await`, and the rest of it runs later. Everything else may run after it: the rest of
//! those bodies, those async functions, every function taken as a value (a timer, a callback, a
//! handler `main` registered before the install), and what they call. When that line is not known (installs in two functions, a function on it called twice or
//! taken as a value), all of the program's code may run after the install. A change found there
//! (the same changes E1 finds) to a variable the installed code reads is reported, unless E1
//! reports the variable already.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::{Ctx, Item};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Stmt, StmtKind as S};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::{in_library, Memo};
use super::reach::constructor;
use super::targets::Literals;
use super::worker_roots::{app_fn, app_slot, call_targets, Returns};
use super::worker_writes::{help_notes, isolate_code, slot_changes, slot_name, Site};
use super::Crossing;

/// Functions above this many in a chain from the entry to the install are not followed.
const MAX_CHAIN: usize = 16;
/// Functions run before the install whose calls are looked at for async ones nothing awaits
/// (`started`); the calls of more are not.
const MAX_STARTED: usize = 10_000;

/// Report E2 for the variables `isolate`'s code reads (module docs). `e1`: the variables E1
/// reported, not reported again; `at`: an install of the values.
pub(super) fn check_late_writes(
    cx: &mut Ctx,
    isolate: &[DefId],
    lits: &Rc<Literals>,
    rets: &mut Returns,
    e1: &FxHashSet<DefId>,
    installed: &[&Crossing],
) {
    let at = installed[0];
    let spans: Vec<Span> = installed.iter().map(|x| x.at).collect();
    let mut read = FxHashSet::default();
    for &d in isolate {
        if app_fn(cx, d) {
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                walk::block(&f.body.block, &mut Reads { cx, out: &mut read });
            }
        }
    }
    read.retain(|s| !e1.contains(s));
    if read.is_empty() {
        return;
    }
    let (cuts, links) = cuts(cx, &spans);
    let in_isolate: FxHashSet<DefId> = isolate.iter().copied().collect();
    // What may run after the install: what the bodies with a cut call after it, and every
    // function taken as a value.
    let mut roots: Vec<DefId> = vec![];
    // The functions called before a cut and run to their end there: their async calls that
    // nothing awaits go on after the install (`started`).
    let mut before: Vec<(DefId, bool)> = vec![];
    for (&d, &cut) in &cuts {
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut calls = SpanCalls::default();
        walk::block(&f.body.block, &mut calls);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        for (span, callee, args) in calls.calls {
            // The call on the line to the install runs its callee up to its own cut.
            if links.contains(&span) {
                continue;
            }
            let targets = call_targets(cx, lits, &callee, &args);
            if span.lo >= cut {
                roots.extend(targets);
            } else {
                let awaited = calls.awaited.contains(&span);
                before.extend(targets.into_iter().map(|g| (g, awaited)));
            }
        }
        for (span, class) in calls.news {
            if span.lo >= cut {
                roots.extend(constructor(cx, class));
            }
        }
        // A callback run before its call returns, made after the cut, runs after the install.
        roots.extend(calls.closures.iter().filter(|c| c.0.lo >= cut).map(|c| c.1));
    }
    roots.extend(started(cx, lits, before));
    roots.extend(taken_as_values(cx));
    // No known line to the install: any of the program's code may run after it.
    if cuts.is_empty() {
        roots.extend(cx.unit_fns().into_iter().filter(|&d| !in_library(cx, d)));
    }
    let after: Vec<DefId> = isolate_code(cx, lits, roots.into_iter());
    let again: FxHashSet<DefId> = after.iter().copied().collect();
    // A body with a cut that may run again after the install has no line before it.
    let mut bodies: Vec<(DefId, Option<u32>)> = after.iter().map(|&d| (d, None)).collect();
    for (&d, &cut) in &cuts {
        if !again.contains(&d) {
            bodies.push((d, Some(cut)));
        }
    }
    let mut found: FxHashMap<DefId, Vec<Site>> = FxHashMap::default();
    let mut order: Vec<DefId> = vec![];
    for (d, cut) in bodies {
        if in_isolate.contains(&d) || !app_fn(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut memo = Memo {
            lits: lits.clone(),
            held: true,
            from: cut.unwrap_or(0),
            ..Memo::default()
        };
        let sites = slot_changes(cx, &f, rets, &mut memo);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        for (slot, site) in sites {
            if !read.contains(&slot) || cut.is_some_and(|c| site.span.lo < c) {
                continue;
            }
            let list = found.entry(slot).or_default();
            if list.is_empty() {
                order.push(slot);
            }
            if !list.iter().any(|s| s.span == site.span) {
                list.push(site);
            }
        }
    }
    for slot in order {
        report(cx, slot, &found[&slot], at);
    }
}

/// The program's entry: the root's top-level statements, or its `main`.
fn entry(cx: &Ctx) -> Option<DefId> {
    let items = &cx.scopes.get(cx.root)?.items;
    let item = (items.get(velt_syntax::SCRIPT_MAIN)).or_else(|| items.get("main"));
    match item {
        Some(Item::Def(d)) if cx.try_fn(*d).is_some() => Some(*d),
        _ => None,
    }
}

/// The bodies on the straight line from the entry to the install, each with where its part
/// after the install starts (module docs), and the calls that make that line; none when the line
/// is not known.
fn cuts(cx: &mut Ctx, spans: &[Span]) -> (FxHashMap<DefId, u32>, Vec<Span>) {
    let none = || (FxHashMap::default(), vec![]);
    let Some(entry) = entry(cx) else {
        return none();
    };
    let fns: Vec<DefId> = cx.unit_fns();
    let mut installs: Vec<(DefId, Span)> = vec![];
    let mut calls_of: FxHashMap<DefId, Vec<(DefId, Span)>> = FxHashMap::default();
    let mut values: FxHashSet<DefId> = FxHashSet::default();
    for &d in &fns {
        if in_library(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut v = Lines {
            cx,
            spans,
            installs: vec![],
            calls: vec![],
            values: vec![],
        };
        walk::block(&f.body.block, &mut v);
        installs.extend(v.installs.into_iter().map(|s| (d, s)));
        for (g, s) in v.calls {
            calls_of.entry(g).or_default().push((d, s));
        }
        values.extend(Lines::values(cx, f));
    }
    // The function the installs are in, then each caller up to the entry.
    let Some(&(mut d, _)) = installs.first() else {
        return none();
    };
    if installs.iter().any(|i| i.0 != d) {
        return none();
    }
    let mut at = installs.iter().map(|i| i.1).min_by_key(|s| s.lo);
    let mut chain: Vec<(DefId, Span)> = vec![];
    while let Some(span) = at {
        chain.push((d, span));
        if d == entry {
            break;
        }
        let callers = calls_of.get(&d).map(Vec::as_slice).unwrap_or(&[]);
        if values.contains(&d) || callers.len() != 1 || chain.len() >= MAX_CHAIN {
            return none();
        }
        // A call in a loop runs its callee's part before the install again after it.
        if let Some(Def::Fn(f)) = &cx.defs[callers[0].0 .0 as usize] {
            if in_loop(f, callers[0].1) {
                return none();
            }
        }
        (d, at) = (callers[0].0, Some(callers[0].1));
    }
    if chain.last().map(|c| c.0) != Some(entry) {
        return none();
    }
    let mut out = FxHashMap::default();
    // Each body's span on the line is the call of the next one up (the install in the first).
    let links: Vec<Span> = chain.iter().skip(1).map(|c| c.1).collect();
    for (d, span) in chain {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return none();
        };
        out.insert(d, statement_start(f, span));
    }
    (out, links)
}

/// Is `span` in a loop of `f`'s body (a `while`, `for` or `for…of`, at any depth)?
fn in_loop(f: &FnDef, span: Span) -> bool {
    struct Loops(Vec<Span>);
    impl Visit for Loops {
        fn stmt(&mut self, s: &Stmt) {
            if let S::While { .. } | S::ForOf { .. } = s.kind {
                self.0.push(s.span);
            }
        }
    }
    let mut loops = Loops(vec![]);
    walk::block(&f.body.block, &mut loops);
    let holds = |s: &Span| s.file == span.file && s.lo <= span.lo && span.hi <= s.hi;
    loops.0.iter().any(holds)
}

/// Where the part of `f`'s body from `span` on starts: the innermost statement that holds `span`
/// (what a branch does before it runs before; `if (…) { fill(cache); serve(…) }`), or the
/// outermost loop that does, whose next turn runs all of it again; the body's tail, or its
/// start, when no statement holds it.
fn statement_start(f: &FnDef, span: Span) -> u32 {
    struct Holding {
        span: Span,
        /// The statements that hold it, outermost first, each with whether it is a loop.
        stmts: Vec<(Span, bool)>,
    }
    impl Visit for Holding {
        fn stmt(&mut self, s: &Stmt) {
            let (a, b) = (s.span, self.span);
            if a.file == b.file && a.lo <= b.lo && b.hi <= a.hi {
                let looped = matches!(s.kind, S::While { .. } | S::ForOf { .. });
                self.stmts.push((a, looped));
            }
        }
    }
    let mut v = Holding {
        span,
        stmts: vec![],
    };
    walk::block(&f.body.block, &mut v);
    if let Some(l) = v.stmts.iter().find(|s| s.1) {
        return l.0.lo;
    }
    if let Some(s) = v.stmts.last() {
        return s.0.lo;
    }
    let holds = |s: Span| s.file == span.file && s.lo <= span.lo && span.hi <= s.hi;
    (f.body.block.value.iter().map(|v| v.span))
        .find(|&s| holds(s))
        .map_or(0, |s| s.lo)
}

/// The async functions that code before the install starts and nothing there awaits: such a call
/// returns at the callee's first `await`, and the rest of the callee runs later, after the
/// install too (`const p = setup(); installOnWorkers(…); await p;`). `calls`: the program's
/// functions called before a cut, each with whether an `await` of its statement holds the call
/// (`await setup()`, `x = await load()`, `await Promise.all([a(), b()])`), which ends it there.
/// Those and the synchronous ones run to their end before the install, so their own calls are
/// looked at the same way.
fn started(cx: &mut Ctx, lits: &Rc<Literals>, calls: Vec<(DefId, bool)>) -> Vec<DefId> {
    let mut out = vec![];
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut work = calls;
    while let Some((d, awaited)) = work.pop() {
        if in_library(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let is_async = f.is_async;
        let mut calls = SpanCalls::default();
        if !is_async || awaited {
            walk::block(&f.body.block, &mut calls);
        }
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        if is_async && !awaited {
            out.push(d);
            continue;
        }
        if !seen.insert(d) || seen.len() > MAX_STARTED {
            continue;
        }
        for (span, callee, args) in calls.calls {
            let awaited = calls.awaited.contains(&span);
            let targets = call_targets(cx, lits, &callee, &args);
            work.extend(targets.into_iter().map(|g| (g, awaited)));
        }
    }
    out
}

/// The program's functions taken as values anywhere (a closure made, a function named), which
/// may run at any time.
fn taken_as_values(cx: &Ctx) -> Vec<DefId> {
    let mut out = vec![];
    for d in cx.unit_fns() {
        if in_library(cx, d) {
            continue;
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            out.extend(Lines::values(cx, f));
        }
    }
    out
}

/// The app's variables a body reads.
struct Reads<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: &'a mut FxHashSet<DefId>,
}

impl Visit for Reads<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Global(d) = e.kind {
            if app_slot(self.cx, d) {
                self.out.insert(d);
            }
        }
    }
}

/// A body's installs (the calls at `spans`), its direct calls of the program's functions, and
/// the functions it takes as values.
struct Lines<'a, 'm> {
    cx: &'a Ctx<'m>,
    spans: &'a [Span],
    installs: Vec<Span>,
    calls: Vec<(DefId, Span)>,
    values: Vec<DefId>,
}

impl Lines<'_, '_> {
    /// The functions taken as values, but for the callbacks a std collection's method runs
    /// before it returns: those run where their call does (module docs).
    fn values(cx: &Ctx, f: &FnDef) -> Vec<DefId> {
        let mut v = Lines {
            cx,
            spans: &[],
            installs: vec![],
            calls: vec![],
            values: vec![],
        };
        walk::block(&f.body.block, &mut v);
        let mut sync = SyncCallbacks { cx, out: vec![] };
        walk::block(&f.body.block, &mut sync);
        v.values.retain(|k| !sync.out.contains(k));
        v.values
    }
}

/// The std collection methods that run a callback they are given before they return, and keep
/// none of it.
const SYNC_METHODS: &[&str] = &[
    "forEach",
    "map",
    "filter",
    "reduce",
    "reduceRight",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
    "sort",
    "toSorted",
];

/// The closures a body gives a std collection's method that runs them before it returns
/// (`items.forEach((x) => …)`).
struct SyncCallbacks<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: Vec<DefId>,
}

impl Visit for SyncCallbacks<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return;
        };
        let sync = self.cx.try_fn(*d).is_some_and(|i| {
            // `std/prelude/array::T[].forEach`, `…::Map<K, V>.forEach#1` name `T[].forEach`, `Map.forEach`.
            let name = i.name.rsplit("::").next().unwrap_or(&i.name);
            let mut plain = String::new();
            let mut depth = 0;
            for c in name.chars() {
                match c {
                    '<' => depth += 1,
                    '>' => depth -= 1,
                    '#' if depth == 0 => break,
                    _ if depth == 0 => plain.push(c),
                    _ => {}
                }
            }
            let collection =
                |c: &str| matches!(c, "T[]" | "Array" | "Map" | "Set" | "ReadonlyArray");
            self.cx.modules[i.module].is_std
                && (plain.rsplit_once('.'))
                    .is_some_and(|(c, m)| collection(c) && SYNC_METHODS.contains(&m))
        });
        if sync {
            for a in args {
                if let E::Closure(k) | E::FnRef(k, _) = a.kind {
                    self.out.push(k);
                }
            }
        }
    }
}

impl Visit for Lines<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { .. } if self.spans.contains(&e.span) => self.installs.push(e.span),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } if !in_library(self.cx, *d) => self.calls.push((*d, e.span)),
            E::Closure(k) | E::FnRef(k, _) => self.values.push(*k),
            _ => {}
        }
    }
}

/// A body's calls and `new`s, each with where it is, and the calls an `await` holds.
#[derive(Default)]
struct SpanCalls {
    calls: Vec<(Span, Callee, Vec<Expr>)>,
    news: Vec<(Span, DefId)>,
    closures: Vec<(Span, DefId)>,
    awaited: FxHashSet<Span>,
}

impl Visit for SpanCalls {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => self.calls.push((e.span, callee.clone(), args.clone())),
            E::New { def, .. } => self.news.push((e.span, *def)),
            E::Closure(k) | E::FnRef(k, _) => self.closures.push((e.span, *k)),
            E::Await(x) => walk::expr(x, &mut Awaited(&mut self.awaited)),
            _ => {}
        }
    }
}

/// The calls inside an `await`'s operand (`SpanCalls::awaited`).
struct Awaited<'a>(&'a mut FxHashSet<Span>);

impl Visit for Awaited<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Call { .. } = e.kind {
            self.0.insert(e.span);
        }
    }
}

/// The error for variable `slot` and the changes found after the install `at`.
fn report(cx: &mut Ctx, slot: DefId, sites: &[Site], at: &Crossing) {
    let name = slot_name(cx, slot);
    let declared = cx.global(slot).map(|g| g.src.span);
    let mut d = Diagnostic::error(
        format!("`{name}` changes after the handler is installed on the workers, but each worker copied it at the install"),
        sites[0].span,
    );
    if let Some(span) = declared {
        d = d.with_label(span, format!("`{name}` is declared here"));
    }
    for s in sites {
        d = d.with_label(s.span, format!("{}, after the install", s.text));
    }
    d = d
        .with_label(at.at, format!("the handler is installed on the workers here, and reads `{name}`"))
        .with_note("Node keeps one copy for the whole process: the code on the workers would see the change");
    let d = help_notes(cx, slot, &name, d);
    cx.error(d);
}
