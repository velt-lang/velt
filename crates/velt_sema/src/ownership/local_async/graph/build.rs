//! Building the graph: a walk over every checked function body. The libraries' functions (std's and the packages')
//! come first, then the program's own, so that the graph of the libraries alone is a graph of its own on the way
//! ([`Libraries`]). A check that `velt dev` keeps has that one, and a save, which edits the program's functions
//! alone, goes on from a copy of it: the libraries are most of what there is to walk.

use std::cell::Cell;
use std::rc::Rc;

use super::{twins, Graph, Home, To, Walk, STORED};
use crate::ctx::Ctx;
use crate::defs::BodyState;
use crate::hir::{Def, DefId};
use crate::kept_checks::surroundings;
use crate::kept_rules::{checks, differing, written, Written};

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
}

/// The functions there are to walk.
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
    fn of(cx: &Ctx) -> Bodies {
        let dead = super::super::rest_branches::dead_closures(cx);
        let twins = twins::only_for_twins(cx);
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
    cx.try_fn(d)
        .is_some_and(|f| Home::of(cx, f.module) == Home::Program)
}

impl Libraries {
    /// Why a save can't go on from it: something its walk read is another.
    fn stands(&self, cx: &Ctx, now: &Bodies) -> Result<(), &'static str> {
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
        // What the passes before wrote of the libraries' definitions is what they wrote then.
        let own = |d: u32| is_own(cx, DefId(d));
        let written = (written(&cx.defs, own), written(&cx.info, own));
        let other = |of: Vec<DefId>| of.into_iter().any(|d| !own(d.0));
        match other(differing(&cx.defs, (&self.before.0, &written.0)))
            || other(differing(&cx.info, (&self.before.1, &written.1)))
        {
            true => Err("a pass before changes a library's definition"),
            false => Ok(()),
        }
    }
}

/// The graph of every checked function body.
pub(in crate::ownership::local_async) fn build(cx: &Ctx) -> Graph {
    let bodies = Bodies::of(cx);
    let kept = cx.rules.libraries().map(|l| (l.stands(cx, &bodies), l));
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
        cx.for_reload.libraries.replace(Some(Rc::new(Libraries {
            graph,
            walked: bodies.libraries.clone(),
            skipped: bodies.skipped.clone(),
            no_rest: bodies.no_rest,
            before: (written(&cx.defs, |_| false), written(&cx.info, |_| false)),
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
