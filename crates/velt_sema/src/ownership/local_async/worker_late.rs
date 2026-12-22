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
//! calls, but for async ones whose promise is not awaited before the install
//! (`const p = setup();` then the install, then `await p`; `super::worker_awaits` has the rule,
//! which takes what it can't show to be awaited as not awaited): such a call
//! returns at the callee's first `await`, and the rest of it runs later. Everything else may run
//! after it: the rest of those bodies, those async functions, every function taken as a value (a
//! timer, a callback, a handler `main` registered before the install), and what they call. When
//! that line is not known (installs in two functions, a function on it called twice or taken as a
//! value), all of the program's code may run after the install. A change found there (the same
//! changes E1 finds) to a variable the installed code reads is reported, unless E1 reports the
//! variable already.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::{Ctx, Item};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Stmt, StmtKind as S, TyId};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::{in_library, Memo};
use super::reach::constructor;
use super::targets::Literals;
use super::worker_awaits::{callbacks, held_calls, settles_after, Held, HeldCalls};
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
    let in_place = callbacks_in_place(cx);
    let (cuts, links) = cuts(cx, &spans);
    let in_isolate: FxHashSet<DefId> = isolate.iter().copied().collect();
    // What may run after the install: what the bodies with a cut call after it, and every
    // function taken as a value.
    let mut roots: Vec<DefId> = vec![];
    // The functions called before a cut and run to their end there: their async calls that
    // nothing awaits go on after the install (`started`).
    let mut before: Vec<Begun> = vec![];
    // The functions that go on after the install, each with the call that starts it.
    let mut begun: Vec<(DefId, Span)> = vec![];
    for (&d, &cut) in &cuts {
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut calls = SpanCalls::default();
        walk::block(&f.body.block, &mut calls);
        let held = held_calls(cx, &f, Some(cut), false);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        for (span, callee, args, ty) in calls.calls {
            // The call on the line to the install runs its callee up to its own cut.
            if links.contains(&span) {
                continue;
            }
            let mut targets = call_targets(cx, lits, &callee, &args);
            if !matches!(callee, Callee::Def(..)) {
                targets.retain(|g| !in_place.contains(g));
            }
            if span.lo >= cut {
                roots.extend(targets);
            } else {
                // A body that returns before the cut never gets to the install.
                let call = Begun {
                    f: d,
                    awaited: held.how(span).is_some(),
                    caught: held.caught(cx, span, ty),
                    at: span,
                };
                before.extend(targets.into_iter().map(|f| Begun { f, ..call }));
                run_callbacks(cx, &callee, &args, call, &mut before, &mut begun);
            }
        }
        for (span, class) in calls.news {
            let made = constructor(cx, class);
            if span.lo >= cut {
                roots.extend(made);
            } else {
                before.extend(made.into_iter().map(|f| Begun {
                    f,
                    awaited: true,
                    caught: held.caught(cx, span, cx.ty.unit),
                    at: span,
                }));
            }
        }
        // A callback run before its call returns, made after the cut, runs after the install.
        roots.extend(calls.closures.iter().filter(|c| c.0.lo >= cut).map(|c| c.1));
    }
    begun.extend(started(cx, lits, &in_place, before));
    roots.extend(begun.iter().map(|b| b.0));
    roots.extend(taken_as_values(cx));
    // No known line to the install: any of the program's code may run after it.
    if cuts.is_empty() {
        roots.extend(cx.unit_fns().into_iter().filter(|&d| !in_library(cx, d)));
    }
    let after: Vec<DefId> = isolate_code(cx, lits, &in_place, roots.into_iter());
    let again: FxHashSet<DefId> = after.iter().copied().collect();
    // A body with a cut that may run again after the install has no line before it.
    let mut bodies: Vec<(DefId, Option<u32>)> = after.iter().map(|&d| (d, None)).collect();
    for (&d, &cut) in &cuts {
        if !again.contains(&d) {
            bodies.push((d, Some(cut)));
        }
    }
    let mut found: FxHashMap<DefId, Vec<Site>> = FxHashMap::default();
    let mut order: Vec<(DefId, DefId)> = vec![];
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
                order.push((slot, d));
            }
            if !list.iter().any(|s| s.span == site.span) {
                list.push(site);
            }
        }
    }
    for (slot, d) in order {
        // The call before the install whose work, not awaited there, makes the first change.
        let begins = (begun.iter())
            .find(|b| isolate_code(cx, lits, &in_place, std::iter::once(b.0)).contains(&d))
            .map(|b| b.1);
        report(cx, slot, &found[&slot], at, begins);
    }
}

/// A function that code before the install calls.
#[derive(Clone, Copy)]
struct Begun {
    f: DefId,
    /// Something awaits its promise before the install (`super::worker_awaits`).
    awaited: bool,
    /// An error it throws may be caught before the install.
    caught: bool,
    /// The call.
    at: Span,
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

/// The async functions that code before the install starts and nothing awaits before it: such a
/// call returns at the callee's first `await`, and the rest of the callee runs later, after the
/// install too (`const p = setup(); installOnWorkers(…); await p;`). `calls`: the program's
/// functions called before a cut. Those awaited there and the synchronous ones run to their end before the install,
/// so their own calls are looked at the same way.
fn started(
    cx: &mut Ctx,
    lits: &Rc<Literals>,
    in_place: &FxHashSet<DefId>,
    calls: Vec<Begun>,
) -> Vec<(DefId, Span)> {
    let mut out = vec![];
    let mut seen: FxHashSet<(DefId, bool, bool)> = FxHashSet::default();
    let mut work = calls;
    while let Some(b) = work.pop() {
        let (d, awaited) = (b.f, b.awaited);
        if in_library(cx, d) || !seen.insert((d, awaited, b.caught)) {
            continue;
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        // Past the bound, the function counts as one that goes on after the install.
        let goes_on = (f.is_async && !awaited) || seen.len() > MAX_STARTED;
        let mut calls = SpanCalls::default();
        if !goes_on {
            walk::block(&f.body.block, &mut calls);
        }
        let held = held_calls(cx, &f, None, b.caught);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        if goes_on {
            out.push((d, b.at));
            continue;
        }
        for (span, callee, args, ty) in calls.calls {
            let awaited = match held.how(span) {
                Some(Held::Awaited) => true,
                Some(Held::Returned) => awaited,
                None => false,
            };
            let mut targets = call_targets(cx, lits, &callee, &args);
            if !matches!(callee, Callee::Def(..)) {
                targets.retain(|g| !in_place.contains(g));
            }
            let call = Begun {
                f: d,
                awaited,
                caught: held.caught(cx, span, ty),
                at: span,
            };
            work.extend(targets.into_iter().map(|f| Begun { f, ..call }));
            run_callbacks(cx, &callee, &args, call, &mut work, &mut out);
        }
        for (span, class) in calls.news {
            work.extend(constructor(cx, class).into_iter().map(|f| Begun {
                f,
                awaited: true,
                caught: held.caught(cx, span, cx.ty.unit),
                at: span,
            }));
        }
    }
    out
}

/// The callbacks a call before the install runs: a collection's method runs them before it
/// returns, and what an async one does after its first `await` is done only when the call's
/// result is awaited (`await Promise.all(names.map(async (n) => …))`); `then`, `catch` and
/// `finally` run them before their own promise settles, so before the install when that is
/// awaited, and at any time otherwise (`later`).
fn run_callbacks(
    cx: &Ctx,
    callee: &Callee,
    args: &[Expr],
    call: Begun,
    before: &mut Vec<Begun>,
    later: &mut Vec<(DefId, Span)>,
) {
    if runs_callbacks_now(cx, callee) || (call.awaited && settles_after(cx, callee)) {
        before.extend(callbacks(args).map(|f| Begun { f, ..call }));
    } else if settles_after(cx, callee) {
        later.extend(callbacks(args).map(|f| (f, call.at)));
    }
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
    /// before it returns, and those of a `then`, `catch` or `finally` whose promise the body
    /// awaits or returns: those run where their call does (`run_callbacks`).
    fn values(cx: &Ctx, f: &FnDef) -> Vec<DefId> {
        let mut v = Lines {
            cx,
            spans: &[],
            installs: vec![],
            calls: vec![],
            values: vec![],
        };
        walk::block(&f.body.block, &mut v);
        let mut sync = Callbacks {
            cx,
            held: held_calls(cx, f, None, false),
            out: vec![],
        };
        walk::block(&f.body.block, &mut sync);
        // One use as a value for each: a named function may be one of another call too.
        for k in sync.out {
            if let Some(i) = v.values.iter().position(|&x| x == k) {
                v.values.swap_remove(i);
            }
        }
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

/// Is `callee` a std collection's method that runs its callback before it returns
/// (`items.forEach((x) => …)`), or `new Promise`, whose executor it runs at once?
fn runs_callbacks_now(cx: &Ctx, callee: &Callee) -> bool {
    let Callee::Def(d, _) = callee else {
        return false;
    };
    cx.try_fn(*d).is_some_and(|i| {
        // `std/prelude/array::T[].forEach`, `…::Map<K, V>.forEach#1` name `T[].forEach`, `Map.forEach`.
        let name = i.name.rsplit("::").next().unwrap_or(&i.name);
        if cx.modules[i.module].is_std && name.starts_with("promiseNew") {
            return true;
        }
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
        let collection = |c: &str| matches!(c, "T[]" | "Array" | "Map" | "Set" | "ReadonlyArray");
        cx.modules[i.module].is_std
            && (plain.rsplit_once('.'))
                .is_some_and(|(c, m)| collection(c) && SYNC_METHODS.contains(&m))
    })
}

/// The closures the program gives a collection's method, `then`, `catch` or `finally`: only that
/// call runs them, so no call through a function value of the same type does.
pub(super) fn callbacks_in_place(cx: &Ctx) -> FxHashSet<DefId> {
    let mut v = InPlace {
        cx,
        out: FxHashSet::default(),
    };
    for d in cx.unit_fns() {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            walk::block(&f.body.block, &mut v);
        }
    }
    v.out
}

struct InPlace<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: FxHashSet<DefId>,
}

impl Visit for InPlace<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Call { callee, args } = &e.kind {
            if runs_callbacks_now(self.cx, callee) || settles_after(self.cx, callee) {
                self.out.extend(args.iter().filter_map(|a| match a.kind {
                    E::Closure(k) => Some(k),
                    _ => None,
                }));
            }
        }
    }
}

/// The callbacks of a body that run where their call does (`Lines::values`).
struct Callbacks<'a, 'm> {
    cx: &'a Ctx<'m>,
    held: HeldCalls,
    out: Vec<DefId>,
}

impl Visit for Callbacks<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let held = self.held.how(e.span).is_some();
        // `await (async () => { … })()`.
        if let (Callee::Indirect(c), true) = (callee, held) {
            self.out.extend(callbacks(std::slice::from_ref(&**c)));
        }
        if runs_callbacks_now(self.cx, callee) || (held && settles_after(self.cx, callee)) {
            self.out.extend(callbacks(args));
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

/// A body's calls and `new`s, each with where it is.
#[derive(Default)]
struct SpanCalls {
    calls: Vec<(Span, Callee, Vec<Expr>, TyId)>,
    news: Vec<(Span, DefId)>,
    closures: Vec<(Span, DefId)>,
}

impl Visit for SpanCalls {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => {
                self.calls
                    .push((e.span, callee.clone(), args.clone(), e.ty))
            }
            E::New { def, .. } => self.news.push((e.span, *def)),
            E::Closure(k) | E::FnRef(k, _) => self.closures.push((e.span, *k)),
            _ => {}
        }
    }
}

/// The error for variable `slot` and the changes found after the install `at`.
/// `begins`: the call before the install whose work makes the first change after it.
fn report(cx: &mut Ctx, slot: DefId, sites: &[Site], at: &Crossing, begins: Option<Span>) {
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
    if let Some(span) = begins {
        d = d.with_label(
            span,
            "this call starts that work, and nothing awaits it on every path to the install",
        );
    }
    d = d
        .with_label(at.at, format!("the handler is installed on the workers here, and reads `{name}`"))
        .with_note("Node keeps one copy for the whole process: the code on the workers would see the change");
    let d = help_notes(cx, slot, &name, d);
    cx.error(d);
}
