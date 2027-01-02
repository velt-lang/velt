//! Generic recursion whose type arguments grow (`f<T>` calling `f<T[]>`), directly or through a
//! cycle of generic functions. Velt compiles each instantiation separately, so such a program
//! has infinitely many instantiations: lowering would never finish, and neither would the
//! passes that propagate requirements through generic calls (`throws`, `record_keys`, `json`).
//! TypeScript reports the same programs as "excessively deep and possibly infinite".
//!
//! The check is the expansion test of generic graphs (ECMA-335 II.9.2): a node per type
//! parameter of a function, and for each place a body instantiates a generic function, an edge
//! from every parameter of the caller to the callee's parameter whose argument mentions it. The
//! edge *grows* when that argument is more than the bare parameter (`T[]`, `Box<T>`). A program
//! has finitely many instantiations iff no growing edge lies on a cycle, i.e. inside one
//! strongly connected component. Instantiations come from direct calls (`Callee::Def`), closures
//! (which share their enclosing function's parameters), the methods a constructed or
//! dynamically converted class runs ([`crate::dispatch`]) and method calls through a type
//! parameter (`s.area<V>(…)`, `s: S`): those run the implementing method of whatever type `S`
//! becomes, so they instantiate the method of every implementation of the interface (its
//! owner's parameters come from inside `S`, which does not grow them; its own from the call's
//! type arguments). A generic method called on an interface value does the same.
//!
//! A growing edge is allowed when its call lies in the `then` block of an `if` whose type
//! predicate rules out objects for the edge's own source parameter (`if (isPrimitive(x))`,
//! `x: T`; hir_encodings.md "Type predicates on a type parameter") and the grown argument is an
//! object type (issue #1251): such a branch is not lowered for an instance whose `T` is an
//! object, so the edge only fires from types that may be primitives, and a growing edge never
//! makes one. If every growing edge of a component is allowed, its instantiations are finite.

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::dispatch::Dispatch;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::inst_sites::ParamCall;
use crate::types::collect_params;

mod any_growth;

/// Type parameter `.1` of function `.0`.
type Node = (DefId, u32);

/// One place a body instantiates another definition.
enum Site {
    /// A generic function or method, with its type arguments.
    Call(DefId, Vec<TyId>),
    /// A closure: it runs with its enclosing function's type arguments.
    Closure(DefId),
    /// A class value built or converted to an interface: its methods are instantiated with the
    /// type's arguments.
    Object(TyId),
    /// A method call through a type parameter.
    Param(ParamCall),
    /// A value made `any` (or another dynamic type): the members its glue calls
    /// ([`any_growth`]).
    Any(TyId),
}

/// What makes an edge.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A call, or a value whose methods run.
    Call,
    /// The glue of a value made `any` calls a member ([`any_growth`]).
    Glue,
    /// The glue of a member's result, which goes back as an `any`, calls a member: lowering
    /// bounds how deep such results grow ([`any_growth`]).
    Result,
}

/// An edge of the expansion graph and the call that makes it.
struct Edge {
    from: Node,
    to: Node,
    grows: bool,
    callee: DefId,
    targs: Vec<TyId>,
    span: Span,
    /// The call is only lowered for instances whose source parameter may hold a primitive and
    /// it makes the target an object type (module docs).
    allowed: bool,
    kind: Kind,
}

/// Does [`check`] find a growing cycle of calls (without reporting it)? For a pass that runs
/// before it and would carry types around such a cycle
/// (`any_iface_sites::instantiated_conversions`).
pub(crate) fn has_growing_cycle(cx: &mut Ctx) -> bool {
    let sites = collect(cx);
    let edges = edges(cx, sites, false);
    if !edges.iter().any(|e| e.grows) {
        return false;
    }
    let graph = Graph::new(&edges);
    let comp = graph.components();
    (edges.iter()).any(|e| {
        let (a, b) = (graph.index[&e.from], graph.index[&e.to]);
        e.grows && !e.allowed && comp[a] == comp[b]
    })
}

/// Reports every call that instantiates a generic function with ever-growing type arguments
/// (`true`: something was reported; the requirement passes must not run then), and warns at
/// each member whose results grow through `any` alone ([`any_growth`]).
pub(crate) fn check(cx: &mut Ctx) -> bool {
    let sites = collect(cx);
    let edges = edges(cx, sites, true);
    if !edges.iter().any(|e| e.grows) {
        return false;
    }
    let graph = Graph::new(&edges);
    let comp = graph.components();
    let mut reported: FxHashSet<Span> = FxHashSet::default();
    let mut results: Vec<DefId> = vec![];
    for (i, e) in edges.iter().enumerate() {
        let (a, b) = (graph.index[&e.from], graph.index[&e.to]);
        if !e.grows || e.allowed || comp[a] != comp[b] {
            continue;
        }
        if e.kind == Kind::Result {
            if !results.contains(&e.from.0) {
                results.push(e.from.0);
            }
        } else if reported.insert(e.span) {
            let back = graph.path(&edges, b, a, &comp);
            report(cx, &edges, i, &back);
        }
    }
    if reported.is_empty() {
        for m in results {
            any_growth::warn(cx, m);
        }
    }
    !reported.is_empty()
}

/// The instantiation sites of every generic function body (a function without type parameters
/// cannot be part of a growing cycle).
/// The instantiation sites of each generic body, with the type parameters whose primitive guard
/// encloses each (a bit each).
type Sites = Vec<(DefId, Vec<(Site, Span, u64)>)>;

/// Each site comes with its guard bits ([`Sites`]).
fn collect(cx: &mut Ctx) -> Sites {
    let mut out = vec![];
    // In a check by units, std's code the program has (`lazy_std::walks`): a cycle through the
    // rest of std alone was looked for in std's unit. Asked before a body is read (reading one
    // of a unit's decodes it).
    crate::body::lazy_std::prepare_walk(cx);
    // Glue calls members only when the program uses members of an `any`.
    let glue = cx.any.filter(|a| a.members);
    let dynamic = |t: TyId| match (glue, cx.ty.kind(t)) {
        (Some(a), TyKind::Dyn(d, _)) => [a.any, a.unknown, a.object, a.function].contains(d),
        _ => false,
    };
    let tys = &cx.ty;
    let param_of = |t: TyId| match tys.kind(t) {
        TyKind::Param(p) => Some(*p),
        _ => None,
    };
    for i in 0..cx.defs.len() {
        if !crate::body::lazy_std::walks(cx, DefId(i as u32)) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        if f.generics == 0 {
            continue;
        }
        let mut sites = vec![];
        let guards = crate::visit_ref::primitive_guards(&f.body.block, &param_of);
        crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            let guard = guards.get(&(e as *const Expr)).copied().unwrap_or(0);
            if let E::ToDyn { expr, .. } = &e.kind {
                if dynamic(e.ty) {
                    sites.push((Site::Any(expr.ty), e.span, guard));
                }
            }
            let site = match &e.kind {
                E::Call {
                    callee: Callee::Def(d, targs),
                    ..
                } if !targs.is_empty() => Site::Call(*d, targs.clone()),
                E::Closure(c) => Site::Closure(*c),
                E::New { .. } => Site::Object(e.ty),
                E::ToDyn { expr, .. } => Site::Object(expr.ty),
                E::Call {
                    callee:
                        Callee::ParamMethod {
                            iface,
                            slot,
                            method_type_args,
                            ..
                        },
                    args,
                } => {
                    let Some(recv) = args.first() else { return };
                    Site::Param(ParamCall {
                        recv: recv.ty,
                        iface: *iface,
                        slot: *slot,
                        margs: method_type_args.to_vec(),
                    })
                }
                // A generic method called on an interface value runs the method of every
                // implementation, as a call through a type parameter may.
                E::Call {
                    callee:
                        Callee::Dyn {
                            slot,
                            method_type_args,
                        },
                    args,
                } if !method_type_args.is_empty() => {
                    let Some(recv) = args.first() else { return };
                    let TyKind::Dyn(iface, _) = tys.kind(recv.ty) else {
                        return;
                    };
                    Site::Param(ParamCall {
                        recv: recv.ty,
                        iface: *iface,
                        slot: *slot,
                        margs: method_type_args.to_vec(),
                    })
                }
                _ => return,
            };
            sites.push((site, e.span, guard));
        });
        out.push((DefId(i as u32), sites));
    }
    out
}

/// The edges of `sites`, and with `glue` those of the members glue calls ([`any_growth`]).
fn edges(cx: &mut Ctx, sites: Sites, glue: bool) -> Vec<Edge> {
    let mut dispatch = Dispatch::default();
    let reach = any_growth::Reach::of(cx).filter(|_| glue);
    let mut out = vec![];
    for (f, list) in sites {
        for (site, span, guard) in list {
            let mut kind = Kind::Call;
            let calls = match site {
                Site::Call(g, targs) => vec![(g, targs)],
                Site::Closure(c) => {
                    let n = generics(cx, c);
                    vec![(c, (0..n).map(|p| cx.ty.param(p)).collect())]
                }
                Site::Object(t) => object_calls(cx, &mut dispatch, t),
                Site::Param(p) => param_calls(cx, &p),
                Site::Any(t) => {
                    let Some(reach) = &reach else { continue };
                    kind = Kind::Glue;
                    any_growth::glue_calls(cx, reach, t)
                }
            };
            for (g, targs) in calls {
                call_edges(cx, (f, g), &targs, (span, guard, kind), &mut out);
            }
        }
    }
    if let Some(reach) = &reach {
        any_growth::result_edges(cx, reach, &mut out);
    }
    out
}

/// The constructor and dispatched methods a value of type `t` instantiates.
fn object_calls(cx: &mut Ctx, dispatch: &mut Dispatch, t: TyId) -> Vec<(DefId, Vec<TyId>)> {
    let mut calls = dispatch.targets(cx, t);
    if let TyKind::Adt(d, args) = cx.ty.kind(t).clone() {
        if let Some(ctor) = cx.adt(d).and_then(|a| a.ctor) {
            calls.push((ctor, args));
        }
    }
    calls
}

/// The methods a call through a type parameter may run, with type arguments in terms of the
/// caller's parameters: the one of the receiver's implementation if that is known, else the
/// method of every implementation, its owner's parameters standing for parts of the receiver.
fn param_calls(cx: &mut Ctx, p: &ParamCall) -> Vec<(DefId, Vec<TyId>)> {
    if !matches!(cx.ty.kind(p.recv), TyKind::Param(_)) {
        if let Some(call) = p.resolve(cx) {
            return vec![call];
        }
    }
    let mut out = vec![];
    for imp in (cx.impls.iter()).filter(|i| i.iface == p.iface && cx.has_impl(i)) {
        let Some(&m) = imp.methods.get(p.slot as usize) else {
            continue;
        };
        let is_default = cx
            .iface(p.iface)
            .and_then(|i| i.methods.get(p.slot as usize))
            .is_some_and(|d| d.default == Some(m));
        // A generic closure (`body::expr::generic_values`) runs at the type arguments of the
        // function that made it, which reach it where it is made (`Site::Closure`), then the
        // call's: those stand for nothing here.
        if let TyKind::Closure(c) = *cx.ty.kind(imp.ty) {
            let own = generics(cx, c).saturating_sub(p.margs.len() as u32) as usize;
            let mut targs = vec![cx.ty.error; own];
            targs.extend(p.margs.iter().copied());
            out.push((m, targs));
            continue;
        }
        let owner = if is_default {
            imp.iface_args.len() + 1
        } else {
            imp.generics as usize
        };
        let mut targs: Vec<TyId> = (0..owner as u32)
            .map(|k| owner_arg(cx, p.recv, &imp.iface_args, k))
            .collect();
        targs.extend(p.margs.iter().copied());
        out.push((m, targs));
    }
    out
}

/// What owner parameter `k` of an implementation of the interface at `iface_args` is in a call on
/// `recv`: on an interface value the type argument it is there (`Impl<T> implements I<T>` called
/// as an `I<T[]>`), and nothing where the interface's arguments don't name it, since then the
/// object says it, which was made elsewhere (the adapter of a value of any `App<T>` as an
/// `App<any>`, `iface_adapt_dynamic.rs`); else a part of `recv`.
fn owner_arg(cx: &Ctx, recv: TyId, iface_args: &[TyId], k: u32) -> TyId {
    let TyKind::Dyn(_, args) = cx.ty.kind(recv) else {
        return recv;
    };
    let is = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::Param(p) if *p == k);
    if let Some(j) = iface_args.iter().position(is) {
        return args.get(j).copied().unwrap_or(recv);
    }
    let mut named = false;
    for &t in iface_args {
        cx.ty.visit(t, &mut |x| {
            named |= matches!(x, TyKind::Param(p) if *p == k)
        });
    }
    match named {
        true => recv,
        false => cx.ty.error,
    }
}

/// The edges of a call from `f` to `g` (`guard`: the bits of the parameters whose primitive
/// guard encloses it).
fn call_edges(
    cx: &Ctx,
    (f, g): (DefId, DefId),
    targs: &[TyId],
    (span, guard, kind): (Span, u64, Kind),
    out: &mut Vec<Edge>,
) {
    for (j, t) in targs.iter().enumerate() {
        let mut ps = vec![];
        collect_params(&cx.ty, *t, &mut ps);
        let object = cx.object_only(*t);
        for p in ps {
            let bare = matches!(cx.ty.kind(*t), TyKind::Param(q) if *q == p);
            let guarded = 1u64.checked_shl(p).is_some_and(|b| guard & b != 0);
            out.push(Edge {
                from: (f, p),
                to: (g, j as u32),
                grows: !bare,
                callee: g,
                targs: targs.to_vec(),
                span,
                allowed: !bare && guarded && object,
                kind,
            });
        }
    }
}

fn generics(cx: &Ctx, d: DefId) -> u32 {
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => f.generics,
        _ => 0,
    }
}

/// The expansion graph as adjacency lists over dense node indices (also of type definitions'
/// parameters, `crate::expansive_types`).
pub(crate) struct Graph {
    pub(crate) index: FxHashMap<Node, usize>,
    /// Outgoing edges (indices into the edge list) per node.
    out: Vec<Vec<usize>>,
    /// Target node per edge.
    to: Vec<usize>,
}

impl Graph {
    fn new(edges: &[Edge]) -> Graph {
        let pairs: Vec<(Node, Node)> = edges.iter().map(|e| (e.from, e.to)).collect();
        Graph::of(&pairs)
    }

    /// The graph of these edges (`(from, to)`), numbered in order.
    pub(crate) fn of(edges: &[(Node, Node)]) -> Graph {
        let mut g = Graph {
            index: FxHashMap::default(),
            out: vec![],
            to: vec![],
        };
        for &(from, to) in edges {
            let a = g.node(from);
            let b = g.node(to);
            g.out[a].push(g.to.len());
            g.to.push(b);
        }
        g
    }

    fn node(&mut self, n: Node) -> usize {
        let next = self.out.len();
        let i = *self.index.entry(n).or_insert(next);
        if i == next {
            self.out.push(vec![]);
        }
        i
    }

    /// The strongly connected component of each node (Tarjan's algorithm, iterative so a long
    /// call chain cannot overflow the stack).
    pub(crate) fn components(&self) -> Vec<usize> {
        let n = self.out.len();
        let (mut low, mut num) = (vec![0usize; n], vec![usize::MAX; n]);
        let (mut comp, mut on_stack) = (vec![usize::MAX; n], vec![false; n]);
        let (mut stack, mut counter, mut comps) = (vec![], 0, 0);
        for root in 0..n {
            if num[root] != usize::MAX {
                continue;
            }
            // Frames: (node, next outgoing edge to visit).
            let mut frames = vec![(root, 0usize)];
            num[root] = counter;
            low[root] = counter;
            counter += 1;
            stack.push(root);
            on_stack[root] = true;
            while let Some(&mut (v, ref mut next)) = frames.last_mut() {
                if let Some(&e) = self.out[v].get(*next) {
                    *next += 1;
                    let w = self.to[e];
                    if num[w] == usize::MAX {
                        num[w] = counter;
                        low[w] = counter;
                        counter += 1;
                        stack.push(w);
                        on_stack[w] = true;
                        frames.push((w, 0));
                    } else if on_stack[w] {
                        low[v] = low[v].min(num[w]);
                    }
                    continue;
                }
                frames.pop();
                if let Some(&(parent, _)) = frames.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == num[v] {
                    while let Some(w) = stack.pop() {
                        on_stack[w] = false;
                        comp[w] = comps;
                        if w == v {
                            break;
                        }
                    }
                    comps += 1;
                }
            }
        }
        comp
    }

    /// The edges of a shortest path from `from` to `to` inside their component.
    fn path(&self, edges: &[Edge], from: usize, to: usize, comp: &[usize]) -> Vec<usize> {
        let mut via: FxHashMap<usize, usize> = FxHashMap::default();
        let mut queue = VecDeque::from([from]);
        while let Some(v) = queue.pop_front() {
            if v == to {
                break;
            }
            for &e in &self.out[v] {
                let w = self.to[e];
                if comp[w] == comp[from] && w != from && !via.contains_key(&w) {
                    via.insert(w, e);
                    queue.push_back(w);
                }
            }
        }
        let mut path = vec![];
        let mut at = to;
        while at != from {
            let Some(&e) = via.get(&at) else { break };
            path.push(e);
            at = self.index[&edges[e].from];
        }
        path.reverse();
        path
    }
}

/// Reports growing edge `i`; `back` leads from its callee back to its caller.
fn report(cx: &mut Ctx, edges: &[Edge], i: usize, back: &[usize]) {
    let e = &edges[i];
    let (caller, callee) = (e.from.0, e.callee);
    let names = generic_names(cx, caller);
    let args: Vec<String> = e.targs.iter().map(|t| cx.display_in(*t, &names)).collect();
    let grown = cx.display_in(e.targs[e.to.1 as usize], &names);
    let (f, mut g) = (fn_name(cx, caller), fn_name(cx, callee));
    // A generic closure called through a generic function value (`param_calls`): its own type
    // arguments, the ones the call gives.
    let own = (cx.impls.iter())
        .find(|i| *cx.ty.kind(i.ty) == TyKind::Closure(callee))
        .and_then(|i| cx.iface(i.iface))
        .and_then(|i| i.methods.first())
        .map(|m| m.generics.len());
    let value = own.is_some();
    let args: Vec<String> = match own {
        Some(n) => {
            g = format!("a generic function value made in `{g}`");
            let k = e.targs.len().saturating_sub(n);
            (e.targs[k..].iter())
                .map(|t| cx.display_in(*t, &names))
                .collect()
        }
        None => args,
    };
    let g_called = match value {
        true => g.clone(),
        false => format!("`{g}`"),
    };
    let own = format!("{f}<{}>", names.join(", "));
    // A call from a closure is its enclosing function calling.
    let (fq, gq) = (enclosing_fn(cx, caller), enclosing_fn(cx, callee));
    let cycle = if fq == gq {
        format!("`{f}` calls itself with `{grown}`")
    } else {
        let mut through: Vec<String> = vec![];
        let mut seen = vec![fq, gq];
        for &b in back {
            let d = edges[b].to.0;
            let dq = enclosing_fn(cx, d);
            if !seen.contains(&dq) {
                seen.push(dq);
                through.push(fn_name(cx, d));
            }
        }
        let via = match through.as_slice() {
            [] => String::new(),
            ts => format!(" through `{}`", ts.join("`, `")),
        };
        format!("`{f}` calls {g_called} with `{grown}`, which calls `{f}` again{via}")
    };
    // A cycle closed by glue: a value made `any`, whose member the program calls through it.
    let glue = std::iter::once(i)
        .chain(back.iter().copied())
        .find(|&b| edges[b].kind != Kind::Call);
    let cycle = match glue {
        Some(b) => {
            let m = fn_name(cx, edges[b].callee);
            format!("{cycle} (`{m}` is called through `any`, on a value of the cycle's types)")
        }
        None => cycle,
    };
    cx.error(
        Diagnostic::error(
            match value {
                true => format!(
                    "instantiating {g} at `<{}>` from `{own}` grows without end",
                    args.join(", ")
                ),
                false => format!(
                    "instantiating `{g}<{}>` from `{own}` grows without end",
                    args.join(", ")
                ),
            },
            e.span,
        )
        .with_note(format!(
            "{cycle}: Velt compiles each instantiation separately, so this recursion never ends; use a non-generic helper or a `JsonValue`"
        )),
    );
}

/// The names of `d`'s type parameters (a closure's are its enclosing function's).
fn generic_names(cx: &Ctx, d: DefId) -> Vec<String> {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.generics.names.clone(),
        _ => vec![],
    }
}

/// The qualified name of `d`, or of the function enclosing it if it is a closure.
fn enclosing_fn<'a>(cx: &'a Ctx, d: DefId) -> &'a str {
    let name = match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => f.name.as_str(),
        _ => "?",
    };
    name.split("::{closure").next().unwrap_or(name)
}

/// A function's name as users wrote it (a closure is named after its enclosing function).
fn fn_name(cx: &Ctx, d: DefId) -> String {
    let name = enclosing_fn(cx, d);
    name.rsplit("::").next().unwrap_or(name).to_string()
}
