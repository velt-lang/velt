//! What std's unit keeps of the graph: for each of its functions, what the walk of its body adds
//! to an empty one ([`one`]), which the graph of a program that has the function takes in
//! ([`Graph::add`]) without its body.
//!
//! Only the methods a dispatched call may reach are the program's: they are asked again there
//! ([`super::Dispatched`]). A body with the code of a rest wrapper is walked in each program, as
//! whether that code runs is the program's too (`super::super::rest_branches`).

use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E};
use crate::units::codec::{Codec, Reader, Writer};

use super::super::unknown_callees::targets;
use super::{fields::AnyStore, DynConv, Graph, Indirect, Node, Settle, UntypedCall, Walk};

/// What the unit keeps of a function's body.
#[derive(Clone)]
pub(crate) struct KeptGraph(pub(super) Rc<Graph>);

impl KeptGraph {
    pub(crate) fn of(cx: &Ctx, d: DefId) -> Option<KeptGraph> {
        one(cx, d).map(|g| KeptGraph(Rc::new(g)))
    }
}

impl Codec for KeptGraph {
    fn enc(&self, w: &mut Writer) {
        self.0.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        KeptGraph(Rc::new(Graph::dec(r)))
    }
}

/// The graph of the body of std's function `d` alone; `None` where a program's differs or it has
/// none.
fn one(cx: &Ctx, d: DefId) -> Option<Graph> {
    let mut g = Graph::default();
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return None;
    };
    let mut rest = false;
    crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        if let E::If { cond, .. } = &e.kind {
            rest |= super::super::rest_branches::tests_rest(cond);
        }
    });
    if rest {
        return None;
    }
    let mut w = Walk::of(cx, &mut g, d, false)?;
    w.body();
    // What only a program knows, and what is made again when it is added.
    g.dispatched_calls
        .iter_mut()
        .for_each(|c| c.methods.clear());
    g.ids.clear();
    g.inflows_seen.clear();
    for flags in [&mut g.unknown, &mut g.opaque, &mut g.std_opaque] {
        if !flags.contains(&true) {
            flags.clear();
        }
    }
    if g.inflows.iter().all(|all| all.is_empty()) {
        g.inflows.clear();
    }
    if g.srcs.iter().all(|all| all.is_empty()) {
        g.srcs.clear();
    }
    Some(g)
}

/// With `VELT_UNITS_KEPT_CHECK`: what the body of `d` adds is what is `kept`.
pub(super) fn compare(cx: &Ctx, d: DefId, kept: &KeptGraph) {
    if !crate::body::lazy_std::kept_check() {
        return;
    }
    let bytes = |g: &Graph| {
        let mut w = Writer::new();
        g.enc(&mut w);
        w.finish().0
    };
    let found = one(cx, d);
    assert!(
        found.is_some_and(|g| bytes(&g) == bytes(&kept.0)),
        "ICE: the graph kept of std's function {} is not its body's",
        d.0
    );
}

impl Graph {
    /// Adds the graph `one` of a single body, as walking the body would.
    pub(super) fn add(&mut self, cx: &Ctx, one: &Graph) {
        // Every field, so that a new one fails to build. The last ones are found once the graph
        // is whole.
        let Graph {
            ids: _,
            nodes,
            tys,
            srcs,
            unknown,
            inflows,
            indirect,
            insts,
            dyn_calls,
            parent,
            held,
            seeds,
            roots,
            untyped_calls,
            dyn_fields,
            any_stores,
            opaque,
            std_opaque,
            reads,
            given,
            fn_values,
            dispatched_calls,
            generic_roots,
            news,
            std_inflows,
            inflows_seen: _,
            captures,
            dynamic,
            scrutinees,
            dyn_callee,
            dyn_locals,
            call_results,
            settles,
            callers,
            spawned_calls,
            dispatched: _,
            wild: _,
            std_fed: _,
            untraced: _,
            indirect_by_ty: _,
            wired: _,
            forced: _,
            skipped: _,
        } = one;
        let calls = self.indirect.len() as u32;
        let untyped = self.untyped_calls.len() as u32;
        let stores = self.any_stores.len() as u32;
        let dispatches = self.dispatched_calls.len() as u32;
        let made = self.dynamic.len() as u32;
        let settled = self.settles.len() as u32;
        let scrutinee = self.scrutinees;
        let keys: FxHashMap<usize, _> = dyn_fields.iter().map(|(k, &n)| (n, k)).collect();
        let mut at: Vec<usize> = Vec::with_capacity(nodes.len());
        for (i, node) in nodes.iter().enumerate() {
            let node = match *node {
                Node::Arg(c, k) => Node::Arg(calls + c, k),
                Node::Callee(c) => Node::Callee(calls + c),
                Node::UntypedArg(c, k) => Node::UntypedArg(untyped + c, k),
                Node::UntypedCallee(c) => Node::UntypedCallee(untyped + c),
                Node::AnyStore(k) => Node::AnyStore(stores + k),
                Node::DArg(c, k) => Node::DArg(dispatches + c, k),
                Node::Dyn(k) => Node::Dyn(made + k),
                Node::Scrut(k) => Node::Scrut(scrutinee + k),
                Node::Settle(k) => Node::Settle(settled + k),
                Node::Conv(_) => Node::Conv(self.nodes.len() as u32),
                Node::DynField(_) => {
                    let key = keys[&i];
                    let n = match self.dyn_fields.get(key) {
                        Some(&n) => n,
                        None => {
                            let k = self.dyn_fields.len() as u32;
                            let n = self.node(Node::DynField(k), tys[i]);
                            self.dyn_fields.insert(key.clone(), n);
                            n
                        }
                    };
                    at.push(n);
                    continue;
                }
                Node::Lit(_) | Node::Local(..) | Node::Ret(_) | Node::Global(_) => *node,
            };
            let n = self.node(node, tys[i]);
            at.push(n);
        }
        let to = |ns: &[usize]| -> Vec<usize> { ns.iter().map(|&n| at[n]).collect() };
        // Each of these is empty where it is so of every node ([`one`]).
        for (into, flags) in [
            (&mut self.unknown, unknown),
            (&mut self.opaque, opaque),
            (&mut self.std_opaque, std_opaque),
        ] {
            for (&flag, &n) in flags.iter().zip(&at) {
                into[n] |= flag;
            }
        }
        for (all, &n) in srcs.iter().zip(&at) {
            self.srcs[n].extend(all.iter().map(|&(s, site)| (at[s], site)));
        }
        for (all, &n) in inflows.iter().zip(&at) {
            for &(ty, site) in all {
                if self.inflows_seen.insert((n, None, ty, site)) {
                    self.inflows[n].push((ty, site));
                }
            }
        }
        for (&n, all) in std_inflows {
            for &(d, ty, site) in all {
                if self.inflows_seen.insert((at[n], Some(d), ty, site)) {
                    let of = self.std_inflows.entry(at[n]).or_default();
                    of.push((d, ty, site));
                }
            }
        }
        // What calls through function values gave these locals before.
        for &(n, local) in dyn_locals {
            if let Some(cs) = self.call_results.get(&at[local]).filter(|c| !c.is_empty()) {
                let cs = cs.clone();
                self.dyn_callee.entry(at[n]).or_default().extend(cs);
            }
        }
        for (&n, cs) in dyn_callee {
            self.dyn_callee.entry(at[n]).or_default().extend(to(cs));
        }
        for (&n, cs) in call_results {
            let all = self.call_results.entry(at[n]).or_default();
            for c in to(cs) {
                if !all.contains(&c) {
                    all.push(c);
                }
            }
        }
        self.dyn_locals
            .extend(dyn_locals.iter().map(|&(n, l)| (at[n], at[l])));
        self.scrutinees += scrutinees;
        self.indirect.extend(indirect.iter().map(|c| Indirect {
            ty: c.ty,
            callee: at[c.callee],
            args: to(&c.args),
            span: c.span,
            library: c.library,
            only: c.only,
        }));
        self.untyped_calls
            .extend(untyped_calls.iter().map(|c| UntypedCall {
                callee: at[c.callee],
                name: c.name.clone(),
                method: c.method,
                args: to(&c.args),
                spread: c.spread,
                span: c.span,
                library: c.library,
            }));
        self.any_stores.extend(any_stores.iter().map(|s| AnyStore {
            key: s.key.clone(),
            value: at[s.value],
            object: at[s.object],
        }));
        for c in dispatched_calls {
            let mut c = c.clone();
            c.methods = targets(cx, c.slot);
            for n in c.args.iter_mut().flatten() {
                *n = at[*n];
            }
            self.dispatched_calls.push(c);
        }
        self.dynamic.extend(dynamic.iter().map(|&c| DynConv {
            node: at[c.node],
            ..c
        }));
        self.settles.extend(settles.iter().map(|&s| Settle {
            node: at[s.node],
            ..s
        }));
        for (&n, inner) in captures {
            self.captures.entry(at[n]).or_insert_with(|| to(inner));
        }
        for (&n, all) in reads {
            for &r in all {
                let reads = self.reads.entry(at[n]).or_default();
                if !reads.contains(&r) {
                    reads.push(r);
                }
            }
        }
        self.given.extend(given.iter().map(|&n| at[n]));
        self.seeds
            .extend(seeds.iter().map(|&(n, f, why)| (at[n], f, why)));
        self.held.add(held, &to);
        self.dyn_calls.add(dyn_calls);
        self.parent.extend(parent);
        self.roots.extend(roots);
        self.fn_values.extend(fn_values);
        self.generic_roots.extend(generic_roots);
        self.spawned_calls.extend(spawned_calls);
        for (from, into) in [(insts, &mut self.insts), (news, &mut self.news)] {
            for (d, sites) in from {
                into.entry(*d).or_default().extend(sites.iter().cloned());
            }
        }
        for (d, by) in callers {
            self.callers.entry(*d).or_default().extend(by);
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::sparse::sparse! {
    Graph {
        ids, nodes, tys, srcs, unknown, inflows, indirect, insts, dyn_calls, parent, held, seeds,
        roots, untyped_calls, dyn_fields, any_stores, opaque, std_opaque, reads, given, fn_values,
        dispatched_calls, generic_roots, news, dispatched, wild, std_fed, std_inflows,
        inflows_seen, captures, dynamic, scrutinees, dyn_callee, dyn_locals, call_results,
        untraced, indirect_by_ty, wired, forced, skipped, settles, callers, spawned_calls,
    }
}
