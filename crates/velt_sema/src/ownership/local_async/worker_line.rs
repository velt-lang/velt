//! The line of calls from the program's entry to an install (E2, `super::worker_late`): the bodies on
//! it, each with where its part after the install starts.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, Expr, ExprKind as E};
use crate::ownership::local_closures::walk::{self, Visit};

use super::module_installs::initializer;
use super::worker_implicit::{called_by_std, method_key};
use super::worker_late::{body, entry, in_entry, Before};
use super::worker_nested::first_use;
use super::worker_places::{holds_call, in_loop, statement_start};
use super::worker_roots::{app_fn, app_slot};
use super::worker_uses::{Code, Uses, Way};

/// Functions above this many in a chain from the entry to the install are not followed.
const MAX_CHAIN: usize = 16;

/// The bodies on a straight line to an install, each with where its part after the install starts,
/// and with the install or the call that leads to it.
pub(super) type Line = FxHashMap<Code, (u32, Span)>;

/// Where the part after the install starts, of each body of `line`.
pub(super) fn cuts(line: Line) -> FxHashMap<Code, u32> {
    line.into_iter().map(|(c, (at, _))| (c, at)).collect()
}

impl Before {
    /// The bodies on the straight line from the entry to the install, each with where its part
    /// after the install starts (module docs). When the line is not known, the entry alone, with
    /// its first part that may lead to an install; none when that isn't known either.
    pub(super) fn line(&mut self, cx: &mut Ctx, spans: &[Span]) -> FxHashMap<Code, u32> {
        if let Some(line) = self.line_of(cx, spans) {
            for (&code, &(_, call)) in &line {
                if let Code::Fn(d) = code {
                    self.first_call(cx, d, call, false);
                }
            }
            return cuts(line);
        }
        self.known = false;
        let Some(entry) = self.entry else {
            return FxHashMap::default();
        };
        // The entry called again runs all of it after an install.
        if !self.uses.of(Code::Fn(entry)).is_empty() {
            return FxHashMap::default();
        }
        let installs = installs(cx, spans);
        let first = first_use(cx, self, entry, &installs);
        (first.into_iter().map(|at| (Code::Fn(entry), at))).collect()
    }

    /// `call`, in the body of `d`, is the first that may lead to the install: what it is given is
    /// computed before it (`installOnWorkers(queue.pop()!)`). Not in a loop, whose next turn runs
    /// after the install, unless all it is asked of is `declared` in there. In the call's module
    /// variable's initializer nothing is.
    pub(super) fn first_call(&mut self, cx: &Ctx, d: DefId, call: Span, declared: bool) {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            if holds_call(f, call) && (declared || !in_loop(f, call)) {
                self.calls.insert(Code::Fn(d), call);
            }
        }
    }

    /// Where the entry's part after the last of the installs starts, when the line to each is
    /// known.
    pub(super) fn last_install(&self, cx: &mut Ctx, spans: &[Span]) -> Option<u32> {
        let entry = Code::Fn(self.entry?);
        let mut last = None;
        for s in spans {
            if self.of_another(cx, *s, spans) {
                continue;
            }
            let line = self.line_of(cx, std::slice::from_ref(s))?;
            last = last.max(Some(line.get(&entry)?.0));
        }
        last
    }

    /// Is the install at `s` a package's own, made only while another of `spans` is (what `serve`
    /// installs around the handler the program gives it)?
    fn of_another(&self, cx: &mut Ctx, s: Span, spans: &[Span]) -> bool {
        let others = spans.iter().filter(|&&i| i != s);
        let within =
            |x: Span| (others.clone()).any(|i| i.file == x.file && i.lo <= x.lo && x.hi <= i.hi);
        // A package's install is known by the closure it installs.
        let fns = cx.unit_fns().into_iter();
        let mut work: Vec<Code> = fns
            .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.span == s))
            .map(Code::Fn)
            .collect();
        if work.is_empty() {
            return false;
        }
        let mut seen: FxHashSet<Code> = FxHashSet::default();
        while let Some(code) = work.pop() {
            if !seen.insert(code) {
                continue;
            }
            let Code::Fn(d) = code else { return false };
            if app_fn(cx, d) || self.unknown(cx, d).is_some() {
                return false;
            }
            // One of the package's that nothing uses isn't run.
            let uses = self.uses.of(code).iter().filter(|u| !within(u.span));
            work.extend(uses.map(|u| u.from));
        }
        true
    }

    fn line_of(&self, cx: &mut Ctx, spans: &[Span]) -> Option<Line> {
        let entry = self.entry?;
        // One called again (`await main();` in `main`) installs again after it.
        if !self.uses.of(Code::Fn(entry)).is_empty() {
            return None;
        }
        let installs = installs(cx, spans);
        self.climb(cx, entry, &installs)
    }

    /// The bodies on the straight line from `entry` to the installs `installs`, as
    /// [`Before::line`].
    pub(super) fn climb(
        &self,
        cx: &mut Ctx,
        entry: DefId,
        installs: &[(Code, Span)],
    ) -> Option<Line> {
        // The function the installs are in, then each caller up to the entry.
        let mut at = installs.first()?.0;
        if installs.iter().any(|i| i.0 != at) {
            return None;
        }
        let mut span = installs.iter().map(|i| i.1).min_by_key(|s| s.lo)?;
        let mut out = Line::default();
        loop {
            let d = match at {
                Code::Fn(d) => d,
                // `const inst = installOnWorkers(…);` of the entry's module.
                Code::Slot(g) if cx.global(g).is_some_and(|g| in_entry(cx, g.module)) => {
                    let cut = body(cx, at)?.body.block.stmts[0].span.lo;
                    out.insert(Code::Fn(entry), (cut, span));
                    return Some(out);
                }
                _ => return None,
            };
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                return None;
            };
            // A call in a loop runs its callee's part before the install again after it.
            if at != installs[0].0 && in_loop(f, span) {
                return None;
            }
            out.insert(Code::Fn(d), (statement_start(f, span), span));
            if d == entry {
                return Some(out);
            }
            let [only] = self.uses.of(Code::Fn(d)) else {
                return None;
            };
            let unknown = f.is_generator || self.unknown(cx, d).is_some();
            if unknown || only.way != Way::Call || out.len() >= MAX_CHAIN {
                return None;
            }
            (at, span) = (only.from, only.span);
            if out.contains_key(&at) {
                return None;
            }
        }
    }
}

/// The installs at `spans`, each with the code that makes it.
pub(super) fn installs(cx: &mut Ctx, spans: &[Span]) -> Vec<(Code, Span)> {
    let mut installs: Vec<(Code, Span)> = vec![];
    for d in super::traced::fns_with(cx, spans) {
        if cx.modules[cx.fn_info(d).module].is_std {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut v = Installs(spans, vec![]);
        walk::block(&f.body.block, &mut v);
        installs.extend(v.1.into_iter().map(|s| (Code::Fn(d), s)));
    }
    for i in cx.unit_defs() {
        let g = Code::Slot(DefId(i as u32));
        if let (true, Some(f)) = (app_slot(cx, DefId(i as u32)), body(cx, g)) {
            let mut v = Installs(spans, vec![]);
            walk::block(&f.body.block, &mut v);
            installs.extend(v.1.into_iter().map(|s| (g, s)));
        }
    }
    installs
}

/// Does `velt test` run function `d`?
fn is_test(cx: &Ctx, d: DefId) -> bool {
    let i = cx.fn_info(d);
    let name = i.name.rsplit(['.', ':']).next().unwrap_or_default();
    i.module == cx.root && i.kind == FnKind::Free && name.starts_with("test_")
}

/// Those of the installs at `spans` that are never made: each is in a function of another module
/// than the root's that nothing the program runs names. A root without an entry or tests is a
/// library's, whose functions its users call.
pub(super) fn never_made(cx: &mut Ctx, uses: &Uses, spans: &[Span]) -> FxHashSet<Span> {
    if entry(cx).is_none() && !cx.unit_fns().iter().any(|&d| is_test(cx, d)) {
        return FxHashSet::default();
    }
    let mut out = FxHashSet::default();
    let mut kept = FxHashSet::default();
    // An install a package makes is named by the closure it installs as well.
    for d in super::traced::fns_with(cx, spans) {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut v = At(spans, vec![]);
        walk::block(&f.body.block, &mut v);
        if v.1.is_empty() {
            continue;
        }
        match unused(cx, uses, Code::Fn(d)) {
            true => out.extend(v.1),
            false => kept.extend(v.1),
        }
    }
    for d in cx.unit_defs().into_iter().map(|i| DefId(i as u32)) {
        if let (true, Some(init)) = (cx.global(d).is_some(), initializer(cx, d)) {
            let mut v = At(spans, vec![]);
            walk::expr(init, &mut v);
            kept.extend(v.1);
        }
    }
    out.retain(|s| !kept.contains(s));
    out
}

/// Does no code that may run name `code`'s function?
fn unused(cx: &Ctx, uses: &Uses, code: Code) -> bool {
    let mut seen: FxHashSet<Code> = FxHashSet::default();
    let mut work = vec![code];
    while let Some(c) = work.pop() {
        let Code::Fn(d) = c else { return false };
        if !seen.insert(c) {
            continue;
        }
        let Some(i) = cx.try_fn(d) else { return false };
        let run = cx.modules[i.module].is_std
            || i.module == cx.root
            || i.owner.is_some()
            || (i.kind == FnKind::Closure && uses.of(c).is_empty())
            || cx.c_exports.iter().any(|e| e.def == d);
        if run {
            return false;
        }
        work.extend(uses.of(c).iter().map(|u| u.from));
    }
    true
}

/// The program's closures that only a function nothing calls makes (a class's method that gives a
/// callback, which this program has no use for). `parents`: what makes each closure.
pub(super) fn unmade(
    cx: &mut Ctx,
    uses: &Uses,
    parents: &FxHashMap<DefId, DefId>,
) -> FxHashSet<DefId> {
    let Some(entry) = entry(cx) else {
        return FxHashSet::default();
    };
    let mut idle: FxHashMap<DefId, bool> = FxHashMap::default();
    let mut out = FxHashSet::default();
    for &k in parents.keys() {
        // The function it is written in, through the closures around it.
        let mut p = k;
        while let Some(&outer) = parents.get(&p) {
            p = outer;
        }
        let of = |cx: &Ctx| {
            let Some(i) = cx.try_fn(p).filter(|i| i.kind != FnKind::Closure) else {
                return false;
            };
            let hidden = is_test(cx, p)
                || i.is_getter
                || method_key(cx, p).is_some_and(|(_, key)| crate::defs::is_setter_key(key))
                || called_by_std(cx, p)
                || cx.c_exports.iter().any(|e| e.def == p);
            p != entry && !hidden && uses.of(Code::Fn(p)).is_empty()
        };
        if *idle.entry(p).or_insert_with(|| of(cx)) {
            out.insert(k);
        }
    }
    out
}

/// The expressions at the spans given.
struct At<'a>(&'a [Span], Vec<Span>);

impl Visit for At<'_> {
    fn expr(&mut self, e: &Expr) {
        if self.0.contains(&e.span) {
            self.1.push(e.span);
        }
    }
}

/// A body's installs: the calls at the spans given.
pub(super) struct Installs<'a>(pub(super) &'a [Span], pub(super) Vec<Span>);

impl Visit for Installs<'_> {
    fn expr(&mut self, e: &Expr) {
        if matches!(e.kind, E::Call { .. }) && self.0.contains(&e.span) {
            self.1.push(e.span);
        }
    }
}
