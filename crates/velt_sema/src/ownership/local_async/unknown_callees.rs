//! After the walk (`super::graph::build`): the methods a dispatched call may reach, and the locals
//! of a generic type that cross with their function's instantiations (`Graph::wild`). A function
//! called where the callee is unknown (a closure literal, a function value, a dispatched method)
//! is followed per call site instead (`super::crossing_params`, #2756): its parameters don't
//! make their types crossing for the whole program.

use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr};

use super::graph::{Graph, Node};

/// Mark what the walk can't see the origin of in `g` (module docs).
pub(super) fn mark(cx: &Ctx, g: &mut Graph) {
    // The methods a virtual, interface or bounded call may reach: those in a class's vtable
    // (only methods overridden somewhere have a slot) and an interface's implementations. Their
    // instantiations aren't all shown by their direct calls (`super::resolve_hits`).
    // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds
    // every module, and reading a definition decodes it).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if let Some(v) = cx.vtable_of(DefId(i as u32)) {
            g.dispatched.extend(v.iter().copied());
        }
    }
    for i in &cx.impls {
        g.dispatched.extend(i.methods.iter().copied());
    }
    g.dispatched.sort_by_key(|d| d.0);
    g.dispatched.dedup();
    // A local whose type mentions a type parameter (`T`, `T[]`, `Box<T>`, a `T` read out of one)
    // carries what that type is in its function's instantiations. std's generic callbacks (the
    // prelude's `resolve`) are matched by their instantiations instead (`super::crossing_params`).
    // A generic function's result (`pick(gs)` in `spawn(pick(gs)())`) likewise.
    for (n, node) in g.nodes.iter().enumerate() {
        let (Node::Local(f, _) | Node::Ret(f)) = *node else {
            continue;
        };
        let std = cx.fn_module(f).is_some_and(|m| cx.scopes[m].is_std);
        if !std && super::types::mentions_param(cx, g.tys[n]) {
            g.wild.push(n);
            // Fed by std (`m.get(k)` on a `Map<string, T>`, a std iterator's values): the flow goes
            // into std's own nodes, where the program's type parameters aren't resolved, so this
            // local is resolved through its function's instantiations like one of unknown origin.
            if g.srcs[n].iter().any(|&(m, _)| std_node(cx, g, m)) {
                g.std_fed.push(n);
            }
        }
    }
}

/// What a dispatched call chooses its method from.
#[derive(Clone, Copy)]
pub(super) enum Slot {
    /// The receiver isn't one that says (`super::crossing_params` then takes every dispatched
    /// method).
    Unknown,
    /// A method of an interface.
    Iface(DefId, u32),
    /// A vtable slot of a class.
    Class(DefId, u32),
}

// The encoding of a finished unit (`units::codec`): every variant, so a new one fails to build.
crate::units::codec::enums! {
    Slot {
        0 => Unknown,
        1 => Iface(f0, f1),
        2 => Class(f0, f1),
    }
}

/// What a virtual, interface or bounded call of `callee` with `args` chooses its method from.
pub(super) fn slot(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Slot {
    use crate::hir::TyKind;
    match (callee, args.first().map(|a| cx.ty.kind(a.ty))) {
        (Callee::Dyn { slot, .. }, Some(TyKind::Dyn(iface, _))) => Slot::Iface(*iface, *slot),
        (Callee::ParamMethod { iface, slot, .. }, _) => Slot::Iface(*iface, *slot),
        (Callee::Virtual { slot }, Some(TyKind::Adt(class, _))) => Slot::Class(*class, *slot),
        _ => Slot::Unknown,
    }
}

/// The methods a call may reach: an interface method's implementations (each `ImplDef` lists them
/// in the interface's order), or the vtable slot of the receiver's class and of every class
/// extending it. Empty when that isn't known.
pub(super) fn targets(cx: &Ctx, slot: Slot) -> Vec<DefId> {
    match slot {
        Slot::Iface(iface, slot) => (cx.impls.iter())
            .filter(|i| i.iface == iface)
            .filter_map(|i| i.methods.get(slot as usize).copied())
            .collect(),
        Slot::Class(class, slot) => {
            let mut classes = vec![class];
            classes.extend(super::types::subclasses(cx, class));
            (classes.iter())
                .filter_map(|&c| cx.vtable_of(c)?.get(slot as usize).copied())
                .collect()
        }
        Slot::Unknown => vec![],
    }
}

/// [`targets`] of a call of `callee` with `args`.
pub(super) fn dispatch_targets(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Vec<DefId> {
    targets(cx, slot(cx, callee, args))
}

/// Is node `m` a local or the result of a function in std?
pub(super) fn std_node(cx: &Ctx, g: &Graph, m: usize) -> bool {
    match g.nodes[m] {
        Node::Local(d, _) | Node::Ret(d) => cx.fn_module(d).is_some_and(|m| cx.scopes[m].is_std),
        _ => false,
    }
}
