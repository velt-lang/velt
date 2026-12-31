//! Building the graph: a walk over every checked function body. The libraries' functions (std's and the packages')
//! come first, then the program's own, so that the graph of the libraries alone is a graph of its own on the way
//! ([`Libraries`]). A check that `velt dev` keeps has that one, and a save, which edits the program's functions
//! alone, goes on from a copy of it: the libraries are most of what there is to walk.

use std::cell::Cell;
use std::rc::Rc;

use super::listed::{Kept, Listed};
use super::{twins, Graph, Home, To, Walk, STORED};
use crate::ctx::Ctx;
use crate::defs::BodyState;
use crate::hir::{Def, DefId, TyId};
use crate::kept_checks::surroundings;
use crate::kept_rules::{checks, differing, written, Written};
use crate::units::codec::{content_of, names_types_from};

thread_local! {
    /// Why this thread's last check walked the libraries' functions; `None`: it didn't.
    static LEFT: Cell<Option<&'static str>> = const { Cell::new(Some(NONE_KEPT)) };
}

const NONE_KEPT: &str = "no graph is kept";

/// Why this thread's last check walked the libraries' functions, once: `None`, it went on from their graph.
pub(crate) fn libraries_left() -> Option<&'static str> {
    LEFT.replace(Some(NONE_KEPT))
}

/// The graph of the libraries' functions, and what it was made of.
pub(crate) struct Libraries {
    graph: Graph,
    walked: Vec<DefId>,
    skipped: Vec<DefId>,
    /// Does a function hide parameters (`Walk::no_rest`)?
    no_rest: bool,
    /// What the passes before had written of the definitions, and how many there were.
    before: (Written, Written),
    definitions: usize,
    /// The types of the kept context, and what else a walk reads beside a body.
    types: usize,
    surroundings: [u64; 3],
    /// Where a library's definition that a pass before wrote names a type made since the kept context: how many
    /// types there were, and what those are.
    later: Option<(usize, u64)>,
    /// What the libraries' bodies say of whom they name.
    said: Kept,
}

/// The functions there are to walk.
#[derive(PartialEq)]
struct Bodies {
    /// The libraries' and the program's own.
    libraries: Vec<DefId>,
    own: Vec<DefId>,
    /// The closures of the libraries' that never run ([`Graph::skipped`]), and the program's own.
    skipped: Vec<DefId>,
    own_skipped: Vec<DefId>,
    no_rest: bool,
}

impl Bodies {
    fn of(cx: &Ctx, listed: &Listed) -> Bodies {
        let dead = super::super::rest_branches::dead_closures(cx, listed);
        let twins = twins::only_for_twins(cx, listed);
        let mut out = Bodies {
            libraries: vec![],
            own: vec![],
            skipped: vec![],
            own_skipped: vec![],
            no_rest: !dead.is_empty(),
        };
        for i in 0..cx.defs.len() {
            velt_common::give_up::point();
            let d = DefId(i as u32);
            if dead.contains(&d) {
                match is_own(cx, d) {
                    true => out.own_skipped.push(d),
                    false => out.skipped.push(d),
                }
                continue;
            }
            // In a check by units, std's code the program has (`lazy_std::walks`), asked before
            // the definition is read: reading decodes it.
            if !crate::body::lazy_std::walks(cx, d) {
                continue;
            }
            // (Its record says that it is a function; its body is read when it is walked.)
            let Some(info) = cx.try_fn(d) else {
                continue;
            };
            if info.state != BodyState::Done {
                continue;
            }
            // A std body that isn't live never runs (`body::lazy_std::is_live`): one checked with its
            // module, which no live code calls, would otherwise feed the graph values nothing makes
            // (#2952: the settlers of a `runExecutor` no `new Promise` reaches).
            if cx.scopes[info.module].is_std
                && (twins.contains(&d) || !crate::body::lazy_std::is_live(cx, d))
            {
                if info.kind == crate::defs::FnKind::Closure {
                    out.skipped.push(d);
                }
                continue;
            }
            match Home::of(cx, info.module) {
                Home::Program => out.own.push(d),
                _ => out.libraries.push(d),
            }
        }
        out
    }
}

fn is_own(cx: &Ctx, d: DefId) -> bool {
    (cx.try_fn(d).map(|f| f.module))
        .or_else(|| cx.global(d).map(|g| g.module))
        .is_some_and(|module| Home::of(cx, module) == Home::Program)
}

/// The types from `from` to `to`, as a number for what they are.
fn kinds(cx: &Ctx, from: usize, to: usize) -> u64 {
    let kinds = (from..to).map(|t| content_of(cx.ty.table.kind(TyId(t as u32))));
    content_of(&kinds.collect::<Vec<u64>>())
}

/// [`Libraries::later`].
fn later(cx: &Ctx, types: usize, before: &(Written, Written)) -> Option<(usize, u64)> {
    let of_library = |d: &&u32| !is_own(cx, DefId(**d));
    let names = (before.0.keys().filter(of_library))
        .any(|&d| names_types_from(&cx.defs[d as usize], types))
        || (before.1.keys().filter(of_library))
            .any(|&d| names_types_from(&cx.info[d as usize], types));
    let now = cx.ty.table.len();
    names.then(|| (now, kinds(cx, types, now)))
}

impl Libraries {
    /// Why a save can't go on from it: something its walk read is another.
    ///
    /// What the program's own definitions say is not asked, though a call through an interface or a class of a
    /// library's reaches methods of theirs: which it may reach is in the implementations, which are compared, and
    /// in the program's classes, which no save changes that goes by a kept check (`crate::kept`,
    /// `same_nested_items`). A constant's value is followed where the program names it, and by `outside::shares`
    /// each time.
    fn stands(&self, cx: &Ctx, now: &Bodies, others: &Others) -> Result<(), &'static str> {
        // (What an edit adds comes after all there was.)
        if cx.defs.len() < self.definitions || cx.ty.table.len() < self.types {
            return Err("definitions or types are gone");
        }
        if (self.no_rest, &self.walked, &self.skipped)
            != (now.no_rest, &now.libraries, &now.skipped)
        {
            return Err("other functions of the libraries run");
        }
        if surroundings(cx, self.types)[1..] != self.surroundings[1..] {
            return Err("other implementations or function values");
        }
        let same =
            |&(n, was): &(usize, u64)| n <= cx.ty.table.len() && kinds(cx, self.types, n) == was;
        if !self.later.as_ref().is_none_or(same) {
            return Err("other types in the libraries' definitions");
        }
        match others.defs.is_empty() && !others.info {
            true => Ok(()),
            false => Err("a pass before changes a library's definition"),
        }
    }

    /// Which of the libraries' definitions the passes before wrote otherwise than then.
    fn others(&self, cx: &Ctx) -> Others {
        let own = |d: u32| is_own(cx, DefId(d));
        let written = (written(&cx.defs, own), written(&cx.info, own));
        let of = |all: Vec<DefId>| all.into_iter().filter(|d| !own(d.0)).collect::<Vec<_>>();
        Others {
            defs: of(differing(&cx.defs, (&self.before.0, &written.0))),
            info: !of(differing(&cx.info, (&self.before.1, &written.1))).is_empty(),
        }
    }
}

/// The libraries' definitions that are others than when their graph was made.
struct Others {
    defs: Vec<DefId>,
    /// Is what is said about one another?
    info: bool,
}

/// The graph of every checked function body.
pub(in crate::ownership::local_async) fn build(cx: &Ctx) -> Graph {
    let kept = (cx.rules.libraries())
        // (A definition that isn't there any more has nothing to say.)
        .filter(|l| cx.defs.len() >= l.definitions)
        .map(|l| (l, l.others(cx)));
    let said = (kept.as_ref()).map(|(l, others)| (&l.said, others.defs.iter().copied().collect()));
    let listed = Listed::new(cx, said);
    let bodies = Bodies::of(cx, &listed);
    if checks() && kept.is_some() {
        let whole = Bodies::of(cx, &Listed::new(cx, None));
        assert!(
            bodies == whole,
            "ICE: other functions to walk than the bodies say"
        );
    }
    let kept = kept.map(|(l, others)| (l.stands(cx, &bodies, &others), l));
    let mut g = match kept {
        Some((Ok(()), l)) => {
            crate::timings::say(|| "kept: the graph of the libraries".to_string());
            LEFT.set(None);
            let g = l.graph.clone();
            if checks() {
                let whole = libraries(cx, &bodies);
                if let Some(field) = g.differs(&whole) {
                    panic!("ICE: the graph of the libraries that was kept isn't theirs any more: `{field}`");
                }
            }
            g
        }
        other => {
            if let Some((Err(why), _)) = other {
                LEFT.set(Some(why));
                crate::timings::say(|| format!("the graph of the libraries made again: {why}"));
            }
            libraries(cx, &bodies)
        }
    };
    if let Some(types) = cx.rules.keeps_libraries() {
        let mut graph = g.clone();
        graph.shrink();
        let before = (written(&cx.defs, |_| false), written(&cx.info, |_| false));
        let later = later(cx, types, &before);
        debug_assert!(
            later.is_some() || graph.tys.iter().all(|t| (t.0 as usize) < types),
            "ICE: a value of the libraries' graph has a type that a save numbers anew"
        );
        cx.for_reload.libraries.replace(Some(Rc::new(Libraries {
            later,
            graph,
            said: listed.keep(|d| !is_own(cx, d)),
            walked: bodies.libraries.clone(),
            skipped: bodies.skipped.clone(),
            no_rest: bodies.no_rest,
            before,
            definitions: cx.defs.len(),
            types,
            surroundings: surroundings(cx, types),
        })));
    }
    walk(cx, &mut g, &bodies.own, bodies.no_rest);
    // In the order of the definitions, as each stays on its task.
    g.skipped = bodies.skipped;
    g.skipped.extend(bodies.own_skipped);
    g.skipped.sort_unstable();
    super::finish_walk(cx, &mut g);
    g
}

/// The graph of the libraries' functions alone.
fn libraries(cx: &Ctx, bodies: &Bodies) -> Graph {
    let mut g = Graph::default();
    walk(cx, &mut g, &bodies.libraries, bodies.no_rest);
    g
}

/// Walks the bodies `of`.
fn walk(cx: &Ctx, g: &mut Graph, of: &[DefId], no_rest: bool) {
    for &d in of {
        velt_common::give_up::point();
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let info = cx.fn_info(d);
        let std = cx.scopes[info.module].is_std;
        let mut w = Walk {
            cx,
            g,
            d,
            f,
            home: Home::of(cx, info.module),
            std,
            no_rest,
        };
        let ret = w.ret_node(d);
        // What an async function returns is kept in its promise, in the heap, where a value of
        // unknown origin may be read back (`await g()` through a `() => Promise<unknown>`).
        if f.is_async {
            w.g.seeds.push((ret, STORED, None));
        }
        if std && crate::names_cause::is_setter(cx, d) {
            w.cause_set();
        }
        if std && super::super::record_views::is_write(&f.name) {
            w.view_write();
        }
        w.block(&f.body.block, To::Node(ret, None));
    }
}

/// Which field two graphs differ in: each is named, so a new one is compared too.
macro_rules! differs {
    ($($field:ident)*) => {
        impl Graph {
            fn differs(&self, other: &Graph) -> Option<&'static str> {
                let Graph { $($field),* } = self;
                $(if *$field != other.$field {
                    return Some(stringify!($field));
                })*
                None
            }
        }
    };
}

differs! {
    recursive_limit named consts ids nodes tys srcs
    unknown caught inflows indirect insts dyn_calls parent
    held seeds roots untyped_calls dyn_fields counted cause_param
    writes_views view_stores view_values fills_records fn_fields getters elements
    std_given returned_to parts std_fields std_reads any_stores opaque
    origins std_opaque spreads_extra not_literal reads given fn_values
    dispatched_calls generic_roots news dispatched wild std_fed std_inflows
    inflows_seen captures dynamic from_any scrutinees dyn_callee call_results
    untraced indirect_by_ty wired forced skipped settles callers
    spawned_calls spawn_parents
}

impl Graph {
    /// Gives back the room the lists of each node grew into.
    fn shrink(&mut self) {
        self.srcs.iter_mut().for_each(Vec::shrink_to_fit);
        self.inflows.iter_mut().for_each(Vec::shrink_to_fit);
        self.srcs.shrink_to_fit();
        self.inflows.shrink_to_fit();
        self.nodes.shrink_to_fit();
        self.ids.shrink_to_fit();
        self.inflows_seen.shrink_to_fit();
    }
}
