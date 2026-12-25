//! TRACE, not for merging: with `VELT_CROSSING_TRACE` set, how each closure of the program that
//! crosses to another thread got there, step by step, printed for each error of a check.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};

use super::graph::{Graph, Node, Why, CROSSES};
use super::Propagation;

type From = (Option<usize>, String);

#[derive(Default)]
struct State {
    /// Per node that crosses: where from, how, and for what.
    links: HashMap<usize, (From, Why)>,
    /// What let "any value made dynamic" cross, by the reason.
    dynamic: Vec<(String, From, Why)>,
    /// What let a type cross, by the type and the reason.
    roots: HashMap<String, From>,
    hits: HashMap<String, From>,
    /// The chains of the last walk, by closure.
    chains: Vec<(Span, String)>,
    /// The sources of the last walk.
    sources: Vec<String>,
}

thread_local! {
    static ON: Cell<Option<bool>> = const { Cell::new(None) };
    static NEXT: RefCell<Option<From>> = const { RefCell::new(None) };
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub(super) fn on() -> bool {
    ON.with(|o| {
        o.get().unwrap_or_else(|| {
            let v = std::env::var_os("VELT_CROSSING_TRACE").is_some();
            o.set(Some(v));
            v
        })
    })
}

fn key(w: &Why) -> String {
    format!("{w:?}")
}

fn root_key(t: TyId, w: &Why) -> String {
    format!("{t:?} {:?}", Why { via: None, ..*w })
}

pub(super) fn begin() {
    if on() {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let (chains, sources) = (
                std::mem::take(&mut s.chains),
                std::mem::take(&mut s.sources),
            );
            *s = State {
                chains,
                sources,
                ..State::default()
            };
        });
    }
}

/// The next node that starts to cross does so from `n`, by `how`.
pub(super) fn next(n: Option<usize>, how: impl FnOnce() -> String) {
    if on() {
        let how = how();
        NEXT.with(|x| *x.borrow_mut() = Some((n, how)));
    }
}

/// Node `n` crosses now, for `w`.
pub(super) fn put(n: usize, w: Option<Why>) {
    if on() {
        let from = NEXT.with(|x| x.borrow_mut().take());
        let from = from.unwrap_or((None, "a step this trace does not name".into()));
        if let Some(w) = w {
            STATE.with(|s| s.borrow_mut().links.insert(n, (from, w)));
        }
    }
}

pub(super) fn dynamic(n: Option<usize>, w: &Why, what: impl FnOnce() -> String) {
    if on() {
        STATE.with(|s| {
            let k = key(w);
            s.borrow_mut().dynamic.push((k, (n, what()), *w));
        });
    }
}

pub(super) fn root(n: Option<usize>, t: TyId, w: &Why, what: impl FnOnce() -> String) {
    if on() {
        STATE.with(|s| {
            let k = root_key(t, w);
            let mut s = s.borrow_mut();
            s.roots.entry(k).or_insert_with(|| (n, what()));
        });
    }
}

pub(super) fn hit(n: usize, f: DefId, t: TyId, w: &Why) {
    if on() {
        STATE.with(|s| {
            let k = format!("{f:?} {t:?} {}", key(w));
            s.borrow_mut()
                .hits
                .entry(k)
                .or_insert_with(|| (Some(n), "its type in an instantiation".into()));
        });
    }
}

/// An instantiation `t` of what function `f` holds as `ty` crosses.
pub(super) fn instance(cx: &Ctx, f: DefId, ty: TyId, t: TyId, w: &Why, dynamic: bool) {
    if on() {
        let node = STATE.with(|s| {
            let k = format!("{f:?} {ty:?} {}", key(w));
            s.borrow().hits.get(&k).and_then(|h| h.0)
        });
        let what = || {
            format!(
                "`{}` is `{}` in an instantiation of {}",
                cx.display(ty),
                cx.display(t),
                function(cx, f)
            )
        };
        match dynamic {
            true => self::dynamic(node, w, what),
            false => root(node, t, w, what),
        }
    }
}

/// How `lit` got to cross by its type for `w`.
pub(super) fn by_type(cx: &Ctx, w: &Why) {
    if on() {
        let from = w
            .via
            .and_then(|t| STATE.with(|s| s.borrow().roots.get(&root_key(t, w)).cloned()));
        let via = w
            .via
            .map_or("any closure (a type parameter)".into(), |t| cx.display(t));
        let (n, how) = from.unwrap_or((None, "a value of unknown origin at the boundary".into()));
        next(n, || {
            format!("BY TYPE: may be in a crossing `{via}`; {how}")
        });
    }
}

/// Everything made dynamic crosses, for `w`.
pub(super) fn made_dynamic(w: &Why) {
    if on() {
        let from = STATE.with(|s| {
            let s = s.borrow();
            s.dynamic
                .iter()
                .find(|d| d.0 == key(w))
                .map(|d| d.1.clone())
        });
        let (n, how) = from.unwrap_or((None, "?".into()));
        next(n, || {
            format!("MADE DYNAMIC, and every dynamic value crosses: {how}")
        });
    }
}

pub(super) fn place(cx: &Ctx, s: Span) -> String {
    let Some(m) = cx.modules.iter().find(|m| m.file == s.file) else {
        return format!("?:{}", s.lo);
    };
    format!("{}:byte {}", m.path, s.lo)
}

fn function(cx: &Ctx, d: DefId) -> String {
    cx.try_fn(d).map_or("?".into(), |f| {
        format!("`{}` ({})", f.name, place(cx, f.span))
    })
}

fn node(cx: &Ctx, g: &Graph, n: usize) -> String {
    let what = match g.nodes[n] {
        Node::Lit(d) => format!("closure {}", function(cx, d)),
        Node::Ret(d) => format!("result of {}", function(cx, d)),
        Node::Local(d, l) => {
            let name = match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => {
                    (f.body.locals.get(l.0 as usize)).map_or(String::new(), |x| x.name.clone())
                }
                _ => String::new(),
            };
            format!("`{name}` of {}", function(cx, d))
        }
        Node::Dyn(k) => {
            let d = g.dynamic[k as usize];
            format!(
                "conversion of a `{}` at {}, in {}",
                cx.display(d.from),
                place(cx, d.span),
                function(cx, d.owner)
            )
        }
        Node::Arg(c, i) => {
            let c = &g.indirect[c as usize];
            format!(
                "argument {i} of the call at {}, in {}",
                place(cx, c.span),
                function(cx, c.owner)
            )
        }
        Node::Callee(c) => {
            let c = &g.indirect[c as usize];
            format!(
                "function called at {}, in {}",
                place(cx, c.span),
                function(cx, c.owner)
            )
        }
        Node::DArg(c, i) => {
            let c = &g.dispatched_calls[c as usize];
            format!("argument {i} of the method call at {}", place(cx, c.2))
        }
        other => format!("{other:?}"),
    };
    format!("{what}: `{}`", cx.display(g.tys[n]))
}

fn reason(cx: &Ctx, w: &Why) -> String {
    format!(
        "{:?} at {}{}{}",
        w.boundary,
        place(cx, w.span),
        if w.in_library {
            ", inside a library"
        } else {
            ""
        },
        if w.library { " (a library's own)" } else { "" },
    )
}

fn chain(cx: &Ctx, g: &Graph, from: Option<usize>, indent: &str, most: usize) -> String {
    let mut out = String::new();
    let mut at = from;
    let mut seen = vec![];
    while let Some(n) = at {
        if seen.contains(&n) || seen.len() == most {
            out.push_str(&format!("{indent}... (loops, or is longer)\n"));
            break;
        }
        seen.push(n);
        out.push_str(&format!("{indent}{}\n", node(cx, g, n)));
        let link = STATE.with(|s| s.borrow().links.get(&n).cloned());
        let Some(((next, how), w)) = link else {
            out.push_str(&format!("{indent}  (no step known)\n"));
            break;
        };
        out.push_str(&format!("{indent}  <- {how}\n"));
        if next.is_none() {
            out.push_str(&format!("{indent}  BOUNDARY {}\n", reason(cx, &w)));
        }
        at = next;
    }
    out
}

/// The walk is over: the chain of every closure of the program that crosses.
pub(super) fn end(cx: &Ctx, g: &Graph, p: &Propagation) {
    if !on() {
        return;
    }
    let mut chains = vec![];
    for (n, x) in g.nodes.iter().enumerate() {
        let Node::Lit(c) = *x else { continue };
        let Some(f) = cx.try_fn(c) else { continue };
        if p.flags[n] & CROSSES == 0 || cx.scopes[f.module].is_library {
            continue;
        }
        chains.push((f.span, n));
    }
    // One chain is up to 60 steps: made for the program's own closures alone.
    let made: Vec<_> = (chains.into_iter())
        .map(|(s, n)| (s, chain(cx, g, Some(n), "    ", 60)))
        .collect();
    let found = STATE.with(|s| s.borrow().dynamic.clone());
    let mut said = std::collections::HashSet::new();
    let mut sources = vec![];
    for (k, (n, how), w) in found {
        if sources.len() < 25 && said.insert((n, how.clone(), k)) {
            let c = chain(cx, g, n, "        ", 25);
            // One that crosses only because every dynamic value does is no cause.
            if c.contains("MADE DYNAMIC") {
                continue;
            }
            sources.push(format!("    {how}; {}\n{c}", reason(cx, &w)));
        }
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.chains = made;
        s.sources = sources;
    });
}

/// Prints the errors `diags` of the check that ends with `cx`, with the chain of the closure each
/// is in.
pub(crate) fn errors(cx: &Ctx, what: &str, diags: &[Diagnostic]) {
    if !on() {
        return;
    }
    thread_local! { static COUNT: Cell<u32> = const { Cell::new(0) }; }
    let n = COUNT.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let errors: Vec<_> = diags.iter().filter(|d| d.is_error()).collect();
    eprintln!(
        "CROSSING ==== check {n} ended, {} errors; {what}",
        errors.len()
    );
    let mut threads = false;
    STATE.with(|s| {
        let s = s.borrow();
        for d in errors.iter().take(12) {
            let at = d.labels.first().map(|l| l.span);
            eprintln!(
                "CROSSING error at {}: {}",
                at.map_or("?".into(), |a| place(cx, a)),
                d.message
            );
            for l in d.labels.iter().skip(1) {
                eprintln!("  label at {}: {}", place(cx, l.span), l.message);
            }
            let Some(a) = at else { continue };
            let inside = (s.chains.iter())
                .filter(|(c, _)| c.file == a.file && c.lo <= a.lo && a.hi <= c.hi)
                .min_by_key(|(c, _)| c.hi - c.lo);
            if let Some((_, c)) = inside {
                threads = true;
                eprint!("  CHAIN\n{c}");
            }
        }
        if threads {
            eprintln!(
                "CROSSING all that lets every dynamic value cross in this check ({}):",
                s.sources.len()
            );
            s.sources.iter().for_each(|x| eprint!("{x}"));
        }
    });
}
