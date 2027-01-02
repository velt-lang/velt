//! Sync callbacks a standard-library function runs on other threads (#873): a callback handed to
//! one (a server's handler, run on a task per connection) only reads what it captured, but a
//! function value it reaches (`i.onChange("x")`, with `i.onChange = (v) => { last = v; }`) may
//! assign a variable that function captured itself. Each thread runs a copy, so the assignment
//! changes that copy only, out of sight. Such a call is an error, naming the call and the
//! variable, with a fix-it that shares the variable with `shared(...)` as Node shares it. A
//! closure the program hands to `spawn` itself runs on its copy, as https://veltlang.com/docs/reference/async/ says.
//!
//! What crosses is followed on the graph of [`super`]: the values flowing into a thread boundary,
//! the captures of the closures among them, and through the heap by type ([`super::types`]): a sync
//! closure stored in a field, element or map value is reached when a value the handler reaches has
//! a type holding a function type of its shape, written without generic parameters (the prelude's
//! `resolve`, a `(T) => void`, stands for no callback the user stores), and in the direction values
//! flow ([`fits`]: a `() => void` closure is never a `() => string`). A closure is reached even
//! when no code a request may run reads the field holding it (`w.onClick = …` while the handler
//! reads only `w.name`): each request's copy of `w` copies the closure, and those copies share the
//! variable it captured across threads. Of those, only one [`super`] finds crossing is, which is
//! exact where it is stored in a field of a function type (#6013). A variable declared in a request (a reached async closure,
//! or a closure made inside one) is that request's own, and the closures of a library (std, a
//! package) are not the program's to change, so neither is reported. A reached closure's
//! assignments include those of the closures it makes.
//!
//! When in doubt the check reports: a missed case crashes, while a reported one has the
//! `shared(...)` fix-it. So what a local holds is reached by type, not only when the local is
//! (what it holds may be shared: a field read out of it, an array handed to a constructor).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, IntTy, Intrinsic, Lit, LocalId, Stmt,
    StmtKind as S, TyId, TyKind, UnOp,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::{Boundary, Graph, Node, Why, CROSSES, STORED};
use super::types;

mod bodies;
mod held;
mod message;

use bodies::Bodies;
use held::{homes, root};
use message::{call_site, declaration, report, stored_in_any};

/// Report the sync closures that what crosses to another thread reaches, which assign a
/// variable they captured (module docs); returns the closures reported. `p` holds the
/// flags and reasons found by [`super`]. A closure that crosses itself (one of
/// the seeds) has its own assignments reported by [`super`], and only those of the closures it
/// makes here. `carries`: whether a value of a node's type can hold a function; one that can't (a text)
/// takes nothing across, as in [`super`], whatever else goes through the library's functions it does.
pub(super) fn check_crossing_callbacks(
    cx: &mut Ctx,
    g: &Graph,
    p: &super::Propagation,
) -> FxHashSet<DefId> {
    let (flags, carries) = (&p.flags, &p.carries);
    let mut work: Vec<(usize, Why)> = g
        .seeds
        .iter()
        .filter(|(_, f, _)| *f == CROSSES)
        .filter_map(|&(n, _, w)| w.map(|w| (n, w)))
        .collect();
    // Propagation connects calls through an interface, an any or a function value to
    // their parameters even when srcs has no edge. A callback such a call puts in a
    // sent object has the same reason whether or not its field is also reached by type.
    let dispatched = g
        .dispatched_calls
        .iter()
        .flat_map(|(_, args, ..)| args.iter().flatten());
    let untyped = g.untyped_calls.iter().flat_map(|call| &call.args);
    let indirect = g.indirect.iter().flat_map(|call| &call.args);
    for &n in dispatched.chain(untyped).chain(indirect) {
        if flags[n] & CROSSES == 0 {
            continue;
        }
        if let Some(w) =
            p.why[n].filter(|w| !w.library && w.boundary == Boundary::Channel && w.via.is_some())
        {
            work.push((n, w));
        }
    }
    let mut roots: Vec<(TyId, Why)> = g.roots.clone();
    // The closures that cross themselves: a seed, or what a seed holds directly.
    let crossing: FxHashSet<DefId> = (g.seeds.iter())
        .filter(|(_, f, w)| *f == CROSSES && w.is_some())
        .filter_map(|&(n, _, _)| match g.nodes[n] {
            Node::Lit(c) => Some(c),
            _ => None,
        })
        .collect();
    if work.is_empty() && roots.is_empty() {
        return FxHashSet::default();
    }
    // Where the program stores closures, for the message: only needed when it stores one.
    let user = g.nodes.iter().enumerate().any(
        |(n, node)| matches!(node, Node::Lit(c) if flags[n] & STORED != 0 && !in_library(cx, *c)),
    );
    let mut bodies = if user {
        Bodies::new(cx)
    } else {
        Bodies::default()
    };
    if user {
        bodies.homes = homes(cx, g);
    }
    let mut why: Vec<Option<Why>> = vec![None; g.nodes.len()];
    let below = types::subclass_map(cx);
    let mut seen = FxHashMap::default();
    let mut fns: FxHashMap<TyId, Why> = FxHashMap::default();
    // Several object types can share one field node (by name). Keep the possible
    // holders at a boundary until we know the type of the value stored there.
    let mut holders: FxHashMap<(usize, Span), Vec<(TyId, Why)>> = FxHashMap::default();
    let mut rooted = 0;
    loop {
        while let Some((n, w)) = work.pop() {
            // A node keeps its preferred reason (`Why::rank`): one found later may be better (a
            // value the program hands to a library, after a type inside the library that only
            // happens to have the closure's shape), and only some reasons are reported.
            if !carries[n] || why[n].is_some_and(|old| !w.before(&old, cx)) {
                continue;
            }
            why[n] = Some(w);
            for &(m, site) in &g.srcs[n] {
                if let Some(w) = w.step(matches!(g.nodes[m], Node::Ret(_)), site) {
                    let mut w = w;
                    // The node's type comes from the first declaration, not the
                    // particular store. Keep every edge, choose only the label here.
                    if matches!(g.nodes[n], Node::FnField(_))
                        && matches!(cx.ty.kind(g.tys[m]), TyKind::FnPtr { .. })
                    {
                        if let Some(fields) = holders.get(&(n, w.span)) {
                            w.via = fields
                                .iter()
                                .filter(|(t, h)| h.boundary == w.boundary && fits(cx, g.tys[m], *t))
                                .map(|(_, h)| *h)
                                .reduce(|a, b| if b.before(&a, cx) { b } else { a })
                                .and_then(|h| h.via);
                        }
                    }
                    work.push((m, w));
                }
            }
            if let Some(caps) = g.captures.get(&n) {
                work.extend(caps.iter().map(|&i| (i, w)));
            }
            let ty = g.tys[n];
            // One read from fields that hold only what the graph traces takes what is stored in those
            // along, as in [`super`] (`Propagation::root`), and nothing by its type.
            let installs = w.boundary == Boundary::Install;
            let by_field = !w.library && !installs && !g.fn_fields.open_node(n);
            if by_field {
                let read = g.fn_fields.read_into(n).iter();
                let stored = read.flat_map(|key| g.fn_fields.nodes_of(key));
                work.extend(stored.filter(|&n| flags[n] & CROSSES != 0).map(|n| (n, w)));
            }
            let known = |t| types::fn_like(cx, t) && (by_field || !g.unknown[n]);
            if !matches!(g.nodes[n], Node::Lit(_)) && !known(ty) {
                roots.push((ty, w));
            }
            for &(t, site) in &g.inflows[n] {
                let by_field = by_field && types::fn_like(cx, t);
                if let (true, Some(w)) = (t != ty && !by_field, w.step(false, site)) {
                    roots.push((t, w));
                }
            }
        }
        let mut dynamic = types::Dynamic::with_fn_fields();
        dynamic.by_store = (!g.elements.is_empty()).then_some(&g.elements);
        let found = &roots[rooted..];
        types::crossing_fns(cx, found, &below, &mut seen, &mut fns, &mut dynamic);
        rooted = roots.len();
        // A field of a function type that crosses takes what is stored in it along, as in [`super`]
        // (`Propagation::cross_fn_fields`), and only an open one what its type fits.
        for (n, w) in dynamic.stored {
            if flags[n] & CROSSES != 0 || w.boundary == Boundary::Install {
                work.push((n, w));
            }
        }
        for (key, ty, w) in dynamic.fn_fields {
            if !g.fn_fields.is_open(&key) {
                // As by its type below: only what crosses from the program, and is seen to cross.
                let seen = |n: &usize| flags[*n] & CROSSES != 0 || w.boundary == Boundary::Install;
                let stored = g.fn_fields.nodes_of(&key).into_iter().filter(seen);
                for n in stored.filter(|_| !w.library) {
                    if matches!(g.nodes[n], Node::FnField(_)) && w.via.is_some() {
                        holders.entry((n, w.span)).or_default().push((ty, w));
                    }
                    work.push((n, w));
                }
            } else if fns.get(&ty).is_none_or(|old| w.before(old, cx)) {
                fns.insert(ty, w);
            }
        }
        for (n, node) in g.nodes.iter().enumerate() {
            if !matches!(node, Node::Lit(_)) || flags[n] & STORED == 0 {
                continue;
            }
            // One stored in no field that crosses ([`super`]) isn't reached by its type either.
            // What an installed value holds is no crossing of its own: its type says it.
            let untraced = flags[n] & CROSSES == 0;
            let found = fns
                .iter()
                // Only what crosses from the program: a library's own boundary reaches the
                // program's callbacks along the values the program hands it (`Why::step`), never
                // by the shape of a closure the library keeps (fetch's HTTP/2 session holds an
                // `onClose: (() => void) | null`; its helpers' closures are one per function).
                .filter(|(_, w)| !w.library && (!untraced || w.boundary == Boundary::Install))
                .filter(|(t, _)| !types::mentions_param(cx, **t) && fits(cx, g.tys[n], **t))
                .map(|(_, w)| *w)
                // The preferred reason (`Why::before`, holders named on a tie), never the first
                // in the map's order, which unrelated types change.
                .reduce(|best, w| if w.before(&best, cx) { w } else { best });
            if let Some(w) = found.filter(|w| why[n].is_none_or(|old| w.before(&old, cx))) {
                work.push((n, w));
            }
        }
        if work.is_empty() {
            break;
        }
    }
    let reached: Vec<(DefId, TyId, Why)> = g
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(n, node)| match (node, why[n]) {
            (Node::Lit(c), Some(w)) => Some((*c, g.tys[n], w)),
            _ => None,
        })
        .collect();
    let requests: FxHashSet<DefId> = reached
        .iter()
        .filter(|(c, ..)| matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f)) if f.is_async))
        .map(|(c, ..)| *c)
        .collect();
    // Whether closure `c` crosses itself, not only in what a crossing value holds.
    let crosses = |c: &DefId| (g.ids.get(&Node::Lit(*c))).is_some_and(|&n| flags[n] & CROSSES != 0);
    // An async closure an installed value reaches stays on its task (`Boundary::Install` is no
    // crossing for what the value holds), so [`super`] reports nothing for it.
    let kept: FxHashSet<DefId> = (reached.iter())
        .filter(|(c, _, w)| w.boundary == Boundary::Install && requests.contains(c))
        .map(|(c, ..)| *c)
        .filter(|c| !crosses(c))
        .collect();
    // What a task's own async closure assigns is reported as its capture by [`super`].
    let by_tasks: FxHashSet<(velt_common::FileId, u32)> = (requests.difference(&kept))
        .flat_map(|c| cx.fn_info(*c).mutated_captures.iter())
        .map(|(_, at)| (at.file, at.lo))
        .collect();
    let mut found: Vec<(DefId, TyId, Why, LocalId, String, TyId, Span)> = vec![];
    for &(c, ty, w) in &reached {
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            continue;
        };
        if in_library(cx, c) {
            continue;
        }
        // An installed closure's changes, and those of the closures it makes, are reported by
        // [`super`].
        if w.boundary == Boundary::Install && crosses(&c) {
            continue;
        }
        // A task's closure (and a crossing one) assigning what it captured is reported by
        // [`super`]; one it makes doing so is reported here.
        let nested_only =
            ((f.is_async || f.is_generator) && !kept.contains(&c)) || crossing.contains(&c);
        for (cap, at) in assigned_captures(cx, f, nested_only) {
            // A variable of the request's own closure (or of a closure it makes) is the
            // request's own.
            if request_local(cx, g, c, cap, &requests) {
                continue;
            }
            if by_tasks.contains(&(at.file, at.lo)) {
                continue;
            }
            let local = &f.body.locals[cap.0 as usize];
            // An assignment in a closure made inside another reached closure is reported once.
            if cx.ty.kind(local.ty) != &TyKind::Unit && !found.iter().any(|x| x.6 == at) {
                found.push((c, ty, w, cap, local.name.clone(), local.ty, at));
            }
        }
    }
    // Only what a standard-library function runs on other threads (out of sight), or what a channel
    // hands to another task; a closure the program spawns itself runs on its own copy
    // (https://veltlang.com/docs/reference/async/), and a promise it settles may be awaited here.
    // A channel hands it to another task as well (#2772). Each worker runs its own copy of what is
    // installed on the workers (#5224).
    found.retain(|x| {
        (x.2.in_library && x.2.boundary == Boundary::Spawn)
            || matches!(x.2.boundary, Boundary::Channel | Boundary::Install)
    });
    let mut reported: FxHashSet<DefId> = FxHashSet::default();
    for (c, ty, w, cap, name, cap_ty, at) in found {
        // The closure making the assigning one runs on the other thread itself: no call to show.
        let call = if requests.contains(&c) || crossing.contains(&c) {
            None
        } else {
            call_site(cx, g, &reached, &requests, &bodies, c, ty)
        };
        // A call the compiler made (a callback adapter's hidden `#callback1`) is not the user's:
        // the function itself is reported.
        let call = call.filter(|(callee, _)| !callee.starts_with('#'));
        // An installed value only holds it: whether the workers' code may call it is known once
        // the functions that code runs are (`super::worker_held`).
        if call.is_none() && w.boundary == Boundary::Install {
            continue;
        }
        reported.insert(c);
        let init = declaration(cx, g, c, cap);
        let in_any = stored_in_any(g, flags, c);
        report(cx, &name, cap_ty, at, call, init, (w, in_any));
    }
    reported
}

/// Is capture `cap` of closure `c` a variable declared inside one of `requests` (a request's
/// closure or a closure made inside one), so that each request has its own? Followed through
/// the captures of the closures `c` is made in, up to the function declaring the variable.
fn request_local(cx: &Ctx, g: &Graph, c: DefId, cap: LocalId, requests: &FxHashSet<DefId>) -> bool {
    let (mut d, mut l) = (c, cap);
    for _ in 0..64 {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return false;
        };
        match f.captures.iter().find(|k| k.inner == l) {
            Some(k) => match g.parent.get(&d) {
                Some(&p) => (d, l) = (p, k.outer),
                None => return false,
            },
            // Declared in `d`: a request's own when `d` is a request or made inside one.
            None => return requests.contains(&d) || made_by(g, d, requests),
        }
    }
    false
}

/// Is closure `c` made inside one of `requests`?
fn made_by(g: &Graph, c: DefId, requests: &FxHashSet<DefId>) -> bool {
    let mut d = c;
    for _ in 0..64 {
        match g.parent.get(&d) {
            Some(p) if requests.contains(p) => return true,
            Some(p) => d = *p,
            None => return false,
        }
    }
    false
}

fn in_library(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_library)
}

/// May a closure literal of type `lit` be a function value of type `f`? As
/// [`types::may_be`], and in the direction values flow: a closure returning nothing is never
/// called where a value is expected (`() => void` is not a `() => string`; the reverse is, #776).
pub(super) fn fits(cx: &Ctx, lit: TyId, f: TyId) -> bool {
    let unit = |t: TyId| matches!(cx.ty.kind(t), TyKind::FnPtr { ret, .. } if cx.ty.kind(*ret) == &TyKind::Unit);
    types::may_be(cx, lit, f) && (!unit(lit) || unit(f))
}

/// Calls `f` on every expression of `b`.
fn each_expr(b: &Block, f: &mut dyn FnMut(&Expr)) {
    struct Exprs<'a>(&'a mut dyn FnMut(&Expr));
    impl Visit for Exprs<'_> {
        fn expr(&mut self, e: &Expr) {
            (self.0)(e);
        }
    }
    walk::block(b, &mut Exprs(f));
}

/// The captured variables closure `f` assigns (`x = …`, `x += …`, `x++`), itself or in a
/// closure it makes (`const bump = () => { x++; }`), with the first assignment of each;
/// `nested_only`: only in the closures it makes.
pub(super) fn assigned_captures(cx: &Ctx, f: &FnDef, nested_only: bool) -> Vec<(LocalId, Span)> {
    // `f`'s captures, by the local each one is in the function being searched.
    let caps: FxHashMap<LocalId, LocalId> = f.captures.iter().map(|c| (c.inner, c.inner)).collect();
    let mut out: Vec<(LocalId, Span)> = vec![];
    assignments(cx, f, &caps, &mut out, 0, nested_only);
    out
}

/// The assignments in `f` (and the closures it makes) to locals of `caps`, as the capture of
/// the outermost closure they stand for; `skip`: not those in `f`'s own body.
fn assignments(
    cx: &Ctx,
    f: &FnDef,
    caps: &FxHashMap<LocalId, LocalId>,
    out: &mut Vec<(LocalId, Span)>,
    depth: u32,
    skip: bool,
) {
    let mut inner = vec![];
    each_expr(&f.body.block, &mut |e: &Expr| match &e.kind {
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
            if let Some(&cap) = match place.kind {
                _ if skip => None,
                E::Local(l, _) => caps.get(&l),
                _ => None,
            } {
                if !out.iter().any(|(x, _)| *x == cap) {
                    out.push((cap, e.span));
                }
            }
        }
        E::Closure(k) => inner.push(*k),
        _ => {}
    });
    if depth > 16 {
        return;
    }
    for k in inner {
        let Some(Def::Fn(kf)) = &cx.defs[k.0 as usize] else {
            continue;
        };
        let kcaps: FxHashMap<LocalId, LocalId> = kf
            .captures
            .iter()
            .filter_map(|c| caps.get(&c.outer).map(|&cap| (c.inner, cap)))
            .collect();
        if !kcaps.is_empty() {
            assignments(cx, kf, &kcaps, out, depth + 1, false);
        }
    }
}
