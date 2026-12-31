//! Per call site (#2756): a function called where the callee is unknown (a closure literal or a
//! named function used as a value, through a function value; a method, through a virtual,
//! interface or bounded call) whose parameter crosses makes the argument at that position cross at
//! each call that may reach it, instead of making the parameter's type crossing for the whole
//! program. A closure held only in locals is the callee only of the calls its value reaches
//! ([`held_in_locals`]).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::graph::{Edges, Graph, Home, Node, CROSSES, STORED};
use super::{as_error, instances, outermost, types, Propagation};

/// A call through a function value.
#[derive(Clone, PartialEq)]
pub(super) struct Indirect {
    /// The callee's type.
    pub ty: TyId,
    /// The node of the callee's value (`Node::Callee`).
    pub callee: usize,
    pub args: Vec<usize>,
    pub span: Span,
    /// Whose code the call is in.
    pub home: Home,
    /// The function the call is in.
    pub owner: DefId,
    /// The function whose closures alone the callee may be (a variable of
    /// `crate::defined_accessors`), if known.
    pub only: Option<DefId>,
}

/// Where values go that the graph's edges don't show, for [`held_in_locals`].
#[derive(Clone, Default, PartialEq)]
pub(super) struct Held {
    /// The functions used as values (`E::FnRef`), which may be called with any type arguments,
    /// and those named by code outside every function body (module-level and field initializers,
    /// which the graph does not walk): their results go where the graph does not follow.
    pub referenced: FxHashSet<DefId>,
    /// Nodes whose values are used where the graph does not follow them on: a call's or
    /// comparison's operand, but also a `match` scrutinee its arms bind anew (`f?.(x)`,
    /// `a ?? b`), a destructured value or a started promise `spawn` hands back through its
    /// handle (`await spawn(p)`). No flag: only [`held_in_locals`] stops there.
    pub escapes: Vec<usize>,
    /// Per function called by name: whether every such call reads its result through
    /// `Node::Ret` (none passes more arguments than it has parameters).
    pub direct: FxHashMap<DefId, bool>,
}

/// A closure whose declared parameter crosses (the prelude's `resolve`, a callback that spawns
/// its argument) is called through function values: the argument at that position of every
/// such call whose callee may be the closure crosses too. Returns whether a flag changed.
///
/// A closure whose value reaches neither the heap, nor an unknown callee, nor a boundary is
/// held only by the locals, parameters and results the graph follows ([`held_in_locals`]): it
/// is the callee only of the calls its value flows to, not of every call of a function type its
/// own matches (`Object.defineProperty`'s setter `(v: T) => void`, a `resolve`, is not a
/// stream's `start(controller)` in std).
pub(super) fn crossing_params(cx: &mut Ctx, g: &Graph, p: &mut Propagation) -> bool {
    // A parameter crosses only when a node newly does: nothing new since the last pass.
    if p.params_seen == Some(p.crossing) {
        return false;
    }
    p.params_seen = Some(p.crossing);
    let mut changed = crossing_method_args(cx, g, p);
    changed |= crossing_results(cx, g, p);
    let mut found = vec![];
    let mut fwd: Option<Forward> = None;
    // A named function used as a value, called through function values, with its type where it is
    // used (#2756); and one named only where no walked body names it (a static field's
    // initializer, #2893), with its declared type.
    for (d, ty) in fn_values_all(cx, g, p) {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        // The arguments of a call through the value start at its declared parameters: after any
        // captures and a method's `this`, which the call doesn't pass.
        let skip = f.captures.len() + usize::from(f.self_ty.is_some());
        let declared: Vec<_> = f
            .params
            .iter()
            .skip(skip)
            .map(|p| (p.local, p.ty))
            .collect();
        for (k, (local, pty)) in declared.into_iter().enumerate() {
            if let Some(&i) = g.ids.get(&Node::Local(d, local)) {
                if p.flags[i] & CROSSES != 0 && carries_fn(cx, pty) {
                    found.push((ty, k, i, d, None, false));
                }
            }
        }
    }
    for (n, node) in g.nodes.iter().enumerate() {
        let Node::Lit(c) = *node else { continue };
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            continue;
        };
        let declared: Vec<_> = f
            .params
            .iter()
            .skip(f.captures.len())
            .map(|p| (p.local, p.ty))
            .collect();
        for (k, (local, pty)) in declared.into_iter().enumerate() {
            let Some(&i) = g.ids.get(&Node::Local(c, local)) else {
                continue;
            };
            if p.flags[i] & CROSSES != 0 && carries_fn(cx, pty) {
                let reached = held_in_locals(g, fwd.get_or_insert_with(|| forward(cx, g)), n);
                for ty in instances(cx, g, c, g.tys[n]) {
                    // `resolve` of another type of promise stays on its task (`settles`).
                    if p.settles_here(cx, n, i, ty) {
                        continue;
                    }
                    found.push((ty, k, i, c, reached.clone(), false));
                }
            }
        }
    }
    // A closure made where no body the graph walks makes it (a static field's or an imported
    // module's initializer) has no literal node, and its calls aren't known: a parameter of it
    // that crosses makes the matching argument of every call of its type cross.
    for (i, node) in g.nodes.iter().enumerate() {
        let Node::Local(c, local) = *node else {
            continue;
        };
        if p.flags[i] & CROSSES == 0 || g.ids.contains_key(&Node::Lit(c)) {
            continue;
        }
        if cx
            .try_fn(c)
            .is_none_or(|fi| fi.kind != crate::defs::FnKind::Closure)
        {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            continue;
        };
        let declared = &f.params[f.captures.len().min(f.params.len())..];
        let Some(k) = declared.iter().position(|p| p.local == local) else {
            continue;
        };
        let params: Vec<_> = declared.iter().map(|p| p.ty).collect();
        if !carries_fn(cx, params[k]) {
            continue;
        }
        let ty = match p.unseen_types.get(&c) {
            Some(&t) => t,
            None => {
                let t = fn_value_type(cx, c, params);
                p.unseen_types.insert(c, t);
                t
            }
        };
        found.push((ty, k, i, c, None, true));
    }
    // A closure with no literal node can only be reached through a callee that may hold a value
    // the graph doesn't trace (a field, a module binding, the heap).
    for (ty, k, param, c, reached, unseen) in found {
        let why = p.why[param];
        // What the parameter is where the function is made: a `reason: E` of std's `reject` is a
        // `never` for a promise nothing rejects, which no call gives anything.
        let to = match cx.ty.kind(ty) {
            TyKind::FnPtr { params, .. } => params.get(k).copied(),
            _ => None,
        };
        let to = to.unwrap_or(g.tys[param]);
        if to == cx.ty.never || !carries_fn(cx, to) {
            continue;
        }
        // Calls are grouped by the type called through (`Graph::indirect_by_ty`): one type test
        // per group, not per call.
        let lit = g.ids.get(&Node::Lit(c));
        let calls = (g.indirect_by_ty.iter())
            .filter(|(cty, _)| types::may_be(cx, ty, *cty))
            // At the limits of `instances`, a generic resolver still matches any argument.
            // Ask what the call itself can settle, as for a wired call (`stays_wired`).
            .filter(|(cty, _)| !lit.is_some_and(|&n| p.settles_here(cx, n, param, *cty)))
            .flat_map(|(_, calls)| calls.iter())
            // A wired call's arguments flow into the parameters of the closures it may reach
            // (`graph::wire`): a crossing parameter makes its argument cross along that edge.
            .filter(|&&ci| !g.wired[ci])
            .map(|&ci| &g.indirect[ci]);
        let calls: Vec<_> = calls.collect();
        for call in calls {
            if unseen && !super::graph::untraced_input(g, call.callee) {
                continue;
            }
            // A call through a variable holding only closures of one function
            // (`crate::defined_accessors`) reaches no closure of another.
            if (call.only).is_some_and(|d| outermost(g, d) != outermost(g, c)) {
                continue;
            }
            if reached.as_ref().is_some_and(|r| !r.contains(&call.callee)) {
                continue;
            }
            if let Some(&a) = call.args.get(k) {
                if let Some(w) = why {
                    p.cross_passed(cx, g, call, a, param, w);
                }
                if p.may_add(a, why) {
                    let arg_why = match why {
                        Some(w) => match w.step(false, Some((call.span, call.home))) {
                            Some(w) => Some(w),
                            None => continue,
                        },
                        None => None,
                    };
                    changed |= p.flow_into(cx, g, a, to, arg_why);
                }
            }
        }
    }
    changed
}

/// A virtual, interface or bounded call whose argument a method it may reach lets cross (its
/// parameter at that position crosses): the argument crosses too (#2756). A call whose methods
/// aren't known (`Graph::dispatched_calls`, empty) takes every dispatched method. Returns whether a
/// flag changed.
fn crossing_method_args(cx: &Ctx, g: &Graph, p: &mut Propagation) -> bool {
    let mut changed = false;
    for (targets, args, span, home) in &g.dispatched_calls {
        let all: &[DefId] = match targets.is_empty() {
            true => &g.dispatched,
            false => targets,
        };
        for (pos, a) in args.iter().enumerate() {
            let Some(a) = *a else { continue };
            if !p.may_add(a, None) {
                continue;
            }
            // The method's parameters start with `this`, the receiver at position 0.
            let found = all.iter().filter_map(|m| {
                let Some(Def::Fn(f)) = &cx.defs[m.0 as usize] else {
                    return None;
                };
                let local = f.params.get(pos)?.local;
                let &i = g.ids.get(&Node::Local(*m, local))?;
                (p.flags[i] & CROSSES != 0).then_some((i, p.why[i]))
            });
            // One it crosses whole for goes before one that takes errors alone.
            let found = found.min_by_key(|&(i, w)| as_error::takes_errors(cx, g.tys[i], w));
            let Some((param, why)) = found else { continue };
            if !p.may_add(a, why) {
                continue;
            }
            let arg_why = match why {
                Some(w) => match w.step(false, Some((*span, *home))) {
                    Some(w) => Some(w),
                    None => continue,
                },
                None => None,
            };
            changed |= p.flow_from(cx, g, a, param, arg_why);
        }
    }
    changed
}

/// Per node, the nodes its values flow into: the graph's edges forward, and a closure's
/// capture locals back to the variables they capture, since a closure that assigns a captured
/// variable changes the enclosing function's (a cell, `crate::moves`). A function's result is a
/// sink unless the graph follows it to every caller ([`results_followed`]).
pub(super) fn forward(cx: &Ctx, g: &Graph) -> Forward {
    let mut fwd = Forward::of(cx, g);
    fwd.seeded(g);
    fwd
}

/// Does every caller of `d` read its result through its `Node::Ret`? Only for a function
/// called by name, with no more arguments than parameters, and never otherwise: not a method
/// (dispatch, an interface), a closure or a function used as a value (calls through function
/// values), nor a function nothing calls (`main`, what the host calls).
fn results_followed(cx: &Ctx, g: &Graph, d: DefId) -> bool {
    let free = matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.self_ty.is_none());
    free && !g.parent.contains_key(&d)
        && !g.held.referenced.contains(&d)
        && g.held.direct.get(&d).copied().unwrap_or(false)
}

/// The graph's edges forward ([`forward`]), and the nodes whose values reach a sink directly.
pub(super) struct Forward {
    pub edges: Edges,
    /// But for the graph's seeds.
    always: Vec<bool>,
    sink: Vec<bool>,
}

impl Forward {
    /// Without the graph's seeds as sinks ([`Self::seeded`]).
    pub fn of(cx: &Ctx, g: &Graph) -> Forward {
        let mut always = vec![false; g.nodes.len()];
        for &n in &g.held.escapes {
            always[n] = true;
        }
        for (n, node) in g.nodes.iter().enumerate() {
            if let Node::Ret(d) = *node {
                always[n] |= !results_followed(cx, g, d);
            }
        }
        Forward {
            edges: Edges::of(g),
            always,
            sink: vec![],
        }
    }

    /// The sinks with the seeds `g` has now.
    pub fn seeded(&mut self, g: &Graph) {
        // (The nodes made while calls are wired are parameters: no sinks but as seeds.)
        self.sink.clone_from(&self.always);
        self.sink.resize(g.nodes.len(), false);
        for &(n, _, _) in &g.seeds {
            self.sink[n] = true;
        }
    }
}

/// The nodes the value of closure literal node `n` may flow into (`n` included), if they are
/// all locals, parameters, results and callees the graph follows: `None` when the value reaches
/// a sink (the heap, a boundary, an unknown callee), is used anywhere but as a callee or in
/// what the graph follows on (`Held::escapes`), or is an argument of a call through a function
/// value or a dispatched call, whose parameter the graph does not follow. A closure that
/// captures it holds it in a capture local, which only that closure's body reads: followed like
/// any local, so the flags the capturing closure takes (`Propagation::run`) don't count here.
pub(super) fn held_in_locals(g: &Graph, fwd: &Forward, n: usize) -> Option<FxHashSet<usize>> {
    let mut seen = FxHashSet::default();
    let mut work = vec![n];
    while let Some(m) = work.pop() {
        if !seen.insert(m) {
            continue;
        }
        // An argument of a wired call flows on into the parameters of the closures it may
        // reach (`graph::wire`); another call's goes where the graph doesn't follow.
        let unfollowed = match g.nodes[m] {
            Node::Arg(ci, _) => !g.wired.get(ci as usize).copied().unwrap_or(false),
            Node::DArg(..) => true,
            _ => false,
        };
        if fwd.sink[m] || unfollowed {
            return None;
        }
        work.extend(fwd.edges.from(m).filter(|x| !seen.contains(x)));
    }
    Some(seen)
}

/// Collects into `out` the functions that code outside every function body (module-level and
/// field initializers) calls by name or uses as a value: called from where the graph does not
/// follow, with no type arguments recorded.
pub(super) fn named_outside_bodies(
    cx: &Ctx,
    out: &mut FxHashSet<DefId>,
    insts: &mut FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    news: &mut FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
) {
    let mut named = Named {
        out,
        insts,
        news,
        owner: DefId(0),
    };
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        let info = &cx.info[i];
        named.owner = DefId(i as u32);
        match info {
            DefInfo::Global(gi) => {
                if let Some(init) = &gi.init {
                    walk::expr(init, &mut named);
                }
            }
            DefInfo::Adt(a) => {
                let defaults = a.fields.iter().filter_map(|f| f.default.as_ref());
                for v in defaults.chain(a.redefined.iter().filter_map(|r| r.init.as_ref())) {
                    walk::expr(v, &mut named);
                }
            }
            _ => {}
        }
    }
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let def = &cx.defs[i];
        named.owner = DefId(i as u32);
        match def {
            Some(Def::Global(gd)) => walk::expr(&gd.init, &mut named),
            Some(Def::Adt(a)) => {
                for v in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                    walk::expr(v, &mut named);
                }
                for init in &a.inherited_inits {
                    walk::expr(&init.init, &mut named);
                }
            }
            _ => {}
        }
    }
}

/// Collects the functions an expression calls by name or uses as a value, and, as instantiations
/// of a generic one (`Graph::insts`), the type arguments it names there, made by `owner` (#2952:
/// `const renderer = createRenderer(nodeOps)` at module level is `createRenderer`'s only call);
/// likewise the objects of generic classes and structs it makes (`Graph::news`).
struct Named<'a> {
    out: &'a mut FxHashSet<DefId>,
    insts: &'a mut FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    news: &'a mut FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    owner: DefId,
}

impl Visit for Named<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::FnRef(d, targs)
            | E::Call {
                callee: Callee::Def(d, targs),
                ..
            } => {
                self.out.insert(*d);
                if !targs.is_empty() {
                    let site = (self.owner, targs.clone());
                    self.insts.entry(*d).or_default().push(site);
                }
            }
            E::New { def, type_args, .. } | E::AdtLit { def, type_args, .. }
                if !type_args.is_empty() =>
            {
                let site = (self.owner, type_args.to_vec());
                self.news.entry(*def).or_default().push(site);
            }
            _ => {}
        }
    }
}

/// A value a call through a function value returned (`Graph::call_results`) that crosses, or is
/// stored in the heap: what each closure that call may reach returns crosses, or is stored, with
/// it (#2893: `const j = f(); spawn(j())` where `f` returns a closure that changes what it
/// captured; `keepAndSpawn<Job>(h())`, whose parameter goes into an array). The closures are
/// matched as `crossing_params` matches them: by type, and through where their value flows when
/// it stays in locals, once per call (`Propagation::result_targets`); each result and flag is
/// handled once. Returns whether a flag changed.
fn crossing_results(cx: &mut Ctx, g: &Graph, p: &mut Propagation) -> bool {
    let mut todo: Vec<(usize, usize, u8)> = vec![];
    for (&m, cs) in &g.call_results {
        if !keeps_result(&g.nodes[m]) {
            continue;
        }
        for f in [CROSSES, STORED] {
            let error = f == CROSSES && p.why[m].is_some_and(|w| w.error);
            if p.flags[m] & f != 0 && p.results_done.insert((m, f, error)) {
                todo.extend(cs.iter().map(|&c| (m, c, f)));
            }
        }
    }
    if todo.is_empty() {
        return false;
    }
    if p.call_of.is_empty() {
        p.call_of = (g.indirect.iter().enumerate())
            .map(|(ci, call)| (call.callee, ci))
            .collect();
    }
    let mut changed = false;
    for (m, callee, f) in todo {
        let Some(&ci) = p.call_of.get(&callee) else {
            continue;
        };
        let call = &g.indirect[ci];
        // Std's own calls, and a call through a generic function type (`(T) => U`, which any
        // closure may be), aren't followed this way: std's results are its own, and the
        // program's values reach std through what the graph follows.
        if !follows_result(cx, call.home.library(), call.ty) {
            continue;
        }
        if !p.result_targets.contains_key(&ci) {
            let rets = result_targets(cx, g, p, ci);
            p.result_targets.insert(ci, rets);
        }
        let why = if f == CROSSES { p.why[m] } else { None };
        let rets = p.result_targets[&ci].clone();
        for r in rets {
            match f {
                CROSSES if p.may_add(r, why) => changed |= p.flow_from(cx, g, r, m, why),
                CROSSES => {}
                _ if p.flags[r] & f == 0 => {
                    p.set(r, f, why);
                    changed = true;
                }
                _ => {}
            }
        }
    }
    changed
}

/// Does [`crossing_results`] follow the result of a call through a function value into this node?
/// Only one the program keeps where the graph follows it: in a local, called again (`f()()`),
/// made dynamic, matched, returned straight on (`return f()`) or stored in a field of a function
/// type. An argument of another call through a function value is always taken as stored there
/// (`Arg`), whatever that callee does with it.
pub(super) fn keeps_result(node: &Node) -> bool {
    matches!(
        node,
        Node::Local(..)
            | Node::ConstLocal(..)
            | Node::Callee(_)
            | Node::Dyn(_)
            | Node::Scrut(_)
            | Node::Ret(_)
            | Node::FnField(_)
    )
}

/// Does [`crossing_results`] follow the result of a call through a function value of type `ty`,
/// made in a `library` or not?
pub(super) fn follows_result(cx: &Ctx, library: bool, ty: TyId) -> bool {
    !library && !types::mentions_param(cx, ty)
}

/// The `Ret` nodes of the closures and named functions call `ci` (through a function value) may
/// reach: of a type the call accepts, and reaching its callee where their value stays in locals.
fn result_targets(cx: &mut Ctx, g: &Graph, p: &mut Propagation, ci: usize) -> Vec<usize> {
    let call = &g.indirect[ci];
    let callee = call.callee;
    if p.lit_targets.is_none() {
        p.lit_targets = Some(lit_targets(cx, g));
    }
    let mut out = vec![];
    for (r, insts, reached) in p.lit_targets.as_ref().into_iter().flatten() {
        if reached.as_ref().is_some_and(|set| !set.contains(&callee)) {
            continue;
        }
        if insts.iter().any(|&t| types::may_be(cx, t, call.ty)) {
            out.push(*r);
        }
    }
    for (d, ty) in fn_values_all(cx, g, p) {
        if let (true, Some(&r)) = (types::may_be(cx, ty, call.ty), g.ids.get(&Node::Ret(d))) {
            out.push(r);
        }
    }
    out
}

/// Each closure literal with a `Ret` node: that node, the types the literal has in its function's
/// instantiations, and the callees its value reaches when it stays in locals (`held_in_locals`;
/// `None`: any). Once per inference (`Propagation::lit_targets`): the graph doesn't change.
pub(super) type LitTargets = Vec<(usize, Vec<TyId>, Option<FxHashSet<usize>>)>;

fn lit_targets(cx: &mut Ctx, g: &Graph) -> LitTargets {
    let fwd = forward(cx, g);
    let mut out = vec![];
    for (n, node) in g.nodes.iter().enumerate() {
        let Node::Lit(c) = *node else { continue };
        let Some(&r) = g.ids.get(&Node::Ret(c)) else {
            continue;
        };
        let insts = instances(cx, g, c, g.tys[n]);
        out.push((r, insts, held_in_locals(g, &fwd, n)));
    }
    out
}

/// The named functions used as values (`Graph::fn_values`), and those named only outside every
/// walked body (`Held::referenced` without a use in one: a static field's initializer), each
/// with its type: where it is used, or its declaration's.
fn fn_values_all(cx: &mut Ctx, g: &Graph, p: &mut Propagation) -> Vec<(DefId, TyId)> {
    if let Some(all) = &p.fn_values_all {
        return all.clone();
    }
    let mut out = g.fn_values.clone();
    let mut outside: Vec<DefId> = (g.held.referenced.iter())
        .filter(|d| !g.fn_values.iter().any(|(v, _)| v == *d))
        .copied()
        .collect();
    outside.sort_by_key(|d| d.0);
    for d in outside {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        if !f.captures.is_empty() || f.self_ty.is_some() || f.generics > 0 {
            continue;
        }
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        let ty = fn_value_type(cx, d, params);
        out.push((d, ty));
    }
    p.fn_values_all = Some(out.clone());
    out
}

/// The type of function `d`'s value, with declared parameters `params`: what it returns (a
/// promise of it for an async function, rejecting with what the body throws) and what it throws
/// (`throws::throws_now`), as a call through a function value of that type sees it.
pub(super) fn fn_value_type(cx: &mut Ctx, d: DefId, params: Vec<TyId>) -> TyId {
    let (ret, is_async) = match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => (f.ret, f.is_async),
        _ => (cx.ty.unit, false),
    };
    let never = cx.ty.never;
    let thrown = crate::throws::throws_now(cx, d, &[]).unwrap_or(never);
    let (ret, throws) = match is_async {
        true => (cx.ty.promise_rejecting(ret, thrown), never),
        false => (ret, thrown),
    };
    cx.ty.intern(crate::hir::TyKind::FnPtr {
        params,
        ret,
        throws,
        rest: false,
    })
}

/// May a value of parameter type `t` carry a closure: a function type or a part of one, a type
/// parameter, an interface or a dynamic value, whose contents aren't known? A parameter of another
/// type that crosses carries no closure across (std's `Symbol(description)` puts its string in the
/// symbol's record with `slotPut`, a channel's boundary), so it makes no argument of a call through
/// a function value cross: through `unknown` that value's calls are every call (#3429).
fn carries_fn(cx: &mut Ctx, t: TyId) -> bool {
    types::may_hold_fn(cx, t)
}
