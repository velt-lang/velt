//! Sync closures of the packages a program depends on that run on a copy of what they captured
//! (#8568): given to a `NativeCallback`, sent on a channel, or run by std or another package on other
//! threads. A change one makes is lost there as in the program's own code, which [`super`] and
//! [`super::callbacks`] refuse; of a package's closures they say nothing, as what crosses by its type
//! alone (a `() => void` of some package, and a field of that type std shares) says nothing of code
//! that isn't the program's.
//!
//! So a package's closure is reported where the check of the package by itself reports it: where its
//! value is seen to get to the boundary, along the graph's edges, through the calls of the package
//! itself and of the libraries under it, and never through the program's.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::FileId;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};

use super::graph::{Boundary, Graph, Home, Node, Site, Why, CROSSES};
use super::labels::reaches;
use super::reports::report_mutated;
use super::Crossing;

/// Reports the changes that are the closures' own, and hands the closures on for those they make
/// through calls (`super::changes`).
pub(super) fn check(cx: &mut Ctx, g: &Graph, carries: &[bool]) {
    for package in with_captures(cx, g) {
        for (c, w) in handed_over(cx, g, carries, &package) {
            let before = cx.diags.len();
            super::count_through(cx, c, Some(w));
            report_mutated(cx, c, Some(w), "closure");
            say_whose(cx, before, &package);
            let label = reaches(cx, &w);
            cx.crossing_callbacks.push(Crossing {
                closure: c,
                at: w.span,
                label,
                made_dyn: None,
                given: None,
                installed: false,
                held: None,
            });
        }
    }
}

/// The package function `d` is of, if it is one's the program depends on.
pub(super) fn package_of(cx: &Ctx, d: DefId) -> Option<String> {
    let module = cx.try_fn(d)?.module;
    cx.modules[module].package.clone()
}

/// The errors from `before` on are in `package`, whose code may not be the reader's.
pub(super) fn say_whose(cx: &mut Ctx, before: usize, package: &str) {
    for d in &mut cx.diags[before..] {
        d.notes.push(format!(
            "this is in the package `{package}`, which the program depends on"
        ));
    }
}

/// Is `c` a closure that could lose a change: a sync one that captured something?
fn may_lose(cx: &Ctx, c: DefId) -> bool {
    matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f))
        if !f.is_async && !f.is_generator && !f.captures.is_empty())
}

/// The packages with such closures, in the order of their names.
fn with_captures(cx: &Ctx, g: &Graph) -> Vec<String> {
    if !cx.modules.iter().any(|m| m.is_dependency()) {
        return vec![];
    }
    let of = |n: &Node| match n {
        Node::Lit(c) => package_of(cx, *c).filter(|_| may_lose(cx, *c)),
        _ => None,
    };
    let found: FxHashSet<String> = g.nodes.iter().filter_map(of).collect();
    let mut found: Vec<String> = found.into_iter().collect();
    found.sort_unstable();
    found
}

/// The sync closures of `package` whose values get to a boundary that hands them over, each with why,
/// as the check of the package by itself sees it: its own code is the program's there.
fn handed_over(cx: &Ctx, g: &Graph, carries: &[bool], package: &str) -> Vec<(DefId, Why)> {
    // (None for the program's files: nothing of the program's is known there.)
    let files: FxHashMap<FileId, Home> = (cx.modules.iter())
        .filter_map(|m| {
            let home = match &m.package {
                Some(p) if p == package => Home::Program,
                Some(_) => Home::Package,
                None => m.is_std.then_some(Home::Std)?,
            };
            Some((m.file, home))
        })
        .collect();
    let mut work: Vec<(usize, Why)> = (g.seeds.iter())
        .filter(|(_, f, _)| *f == CROSSES)
        .filter_map(|&(n, _, w)| {
            let w = w.filter(|w| matches!(w.boundary, Boundary::Channel | Boundary::Spawn))?;
            let home = *files.get(&w.span.file)?;
            let (library, std) = (home.library(), home == Home::Std);
            Some((n, Why { library, std, ..w }))
        })
        .collect();
    let mut why: FxHashMap<usize, Why> = FxHashMap::default();
    while let Some((n, w)) = work.pop() {
        if !carries[n] || why.get(&n).is_some_and(|old| !w.before(old, cx)) {
            continue;
        }
        why.insert(n, w);
        for &(m, site) in &g.srcs[n] {
            let site: Site = match site {
                None => None,
                Some((span, _)) => match files.get(&span.file) {
                    Some(&home) => Some((span, home)),
                    None => continue,
                },
            };
            work.extend(
                w.step(matches!(g.nodes[m], Node::Ret(_)), site)
                    .map(|w| (m, w)),
            );
        }
        if let Some(captured) = g.captures.get(&n) {
            work.extend(captured.iter().map(|&m| (m, w)));
        }
        // What is stored in a field the value is read from, where the graph knows all of that.
        if !w.library && !g.fn_fields.open_node(n) {
            let read = g.fn_fields.read_into(n).iter();
            let stored = read.flat_map(|key| g.fn_fields.nodes_of(key));
            work.extend(stored.map(|m| (m, w)));
        }
    }
    let mut found: Vec<(DefId, Why)> = (why.into_iter())
        .filter_map(|(n, w)| match g.nodes[n] {
            Node::Lit(c) if !w.library && w.hands_over() => Some((c, w)),
            _ => None,
        })
        .filter(|&(c, _)| may_lose(cx, c) && package_of(cx, c).as_deref() == Some(package))
        .collect();
    found.sort_by_key(|(c, _)| c.0);
    found
}
