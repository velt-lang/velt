//! The installs (#5224) that only code running on the workers makes: a request handler that starts
//! a server. Such an install copies the module state of the worker it runs on (velt/task
//! `installOnWorkers`), so what `main` changes, and when, matters to the outer install alone
//! (`super::worker_late`).

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};
use crate::ownership::local_closures::walk;

use super::module_installs::initializer;
use super::worker_late::{in_entry, Before};
use super::worker_line::Installs;
use super::worker_places::statement_start;
use super::worker_uses::{Code, Uses, Way};
use super::worker_writes::Isolate;

/// Those of `spans` that only the workers' code makes: each function that leads to one is given to
/// an install where it is written, or used by such functions alone.
pub(super) fn nested_installs(
    cx: &Ctx,
    isolate: &Isolate,
    uses: &Uses,
    spans: &[Span],
) -> FxHashSet<Span> {
    let mut out = FxHashSet::default();
    if spans.len() < 2 {
        return out;
    }
    let isolated: FxHashSet<DefId> = isolate.fns.iter().copied().collect();
    let mut elsewhere: FxHashSet<Span> = FxHashSet::default();
    for d in super::traced::fns_with(cx, spans) {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        if cx.modules[cx.fn_info(d).module].is_std {
            continue;
        }
        let mut v = Installs(spans, vec![]);
        walk::block(&f.body.block, &mut v);
        if v.1.is_empty() {
            continue;
        }
        match on_workers(d, &isolated, uses, spans) {
            true => out.extend(v.1),
            false => elsewhere.extend(v.1),
        }
    }
    out.retain(|s| !elsewhere.contains(s));
    out
}

/// Does only the workers' code run `d`?
fn on_workers(d: DefId, isolated: &FxHashSet<DefId>, uses: &Uses, spans: &[Span]) -> bool {
    let within = |s: Span| (spans.iter()).any(|i| i.file == s.file && i.lo <= s.lo && s.hi <= i.hi);
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut work = vec![d];
    while let Some(d) = work.pop() {
        if !seen.insert(d) {
            continue;
        }
        let of = uses.of(Code::Fn(d));
        if !isolated.contains(&d) || of.is_empty() {
            return false;
        }
        for u in of {
            match u.from {
                _ if u.way == Way::Value && within(u.span) => {}
                Code::Fn(g) => work.push(g),
                _ => return false,
            }
        }
    }
    true
}

/// Where the entry's part starts in which the installs at `spans` may be made, when no single line
/// of calls leads to them (installs in two functions, or a function that installs called for each
/// test): the first statement that calls, or takes as a value, anything that may lead to one.
/// `None` when more than the entry's statements may.
pub(super) fn first_use(
    cx: &mut Ctx,
    before: &Before,
    entry: DefId,
    installs: &[(Code, Span)],
) -> Option<u32> {
    let mut seen: FxHashSet<Code> = FxHashSet::default();
    let mut work: Vec<(Code, Span)> = installs.to_vec();
    let mut first: Option<u32> = None;
    while let Some((code, span)) = work.pop() {
        let at = match code {
            Code::Fn(d) if d == entry => match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => statement_start(f, span),
                _ => return None,
            },
            Code::Slot(g) if cx.global(g).is_some_and(|g| in_entry(cx, g.module)) => {
                initializer(cx, g)?.span.lo
            }
            // An imported module's variable: made before the entry runs.
            Code::Slot(_) => return None,
            Code::Fn(_) | Code::Fields(_) => {
                if !seen.insert(code) {
                    continue;
                }
                if matches!(code, Code::Fn(d) if before.unknown(cx, d).is_some()) {
                    return None;
                }
                work.extend(before.uses.of(code).iter().map(|u| (u.from, u.span)));
                continue;
            }
        };
        first = Some(first.map_or(at, |f| f.min(at)));
    }
    first
}
