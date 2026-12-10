//! Fields of a dynamic type (`any`, `unknown`) in the flow graph (#4688): what the program stores
//! in one, under the field's name, has a node ([`Node::DynField`]). An object of a class with such
//! a field that crosses takes it along (`super::super::types::crossing_fns`), and not everything
//! the program made dynamic.

use crate::defs::DefInfo;
use crate::hir::{DefId, Expr, ExprKind as E, TyKind};

use super::{Graph, Node, To, Walk, STORED};

impl Walk<'_, '_> {
    /// The node of field `index` of class or object type `def`, if its type is a dynamic one.
    pub(super) fn dyn_field(&mut self, def: DefId, index: u32) -> Option<usize> {
        let DefInfo::Adt(a) = &self.cx.info[def.0 as usize] else {
            return None;
        };
        let f = a.fields.get(index as usize)?;
        if !super::super::types::is_dynamic(self.cx, f.ty) {
            return None;
        }
        if let Some(&n) = self.g.dyn_fields.get(&f.name) {
            return Some(n);
        }
        let k = self.g.dyn_fields.len() as u32;
        let n = self.g.node(Node::DynField(k), f.ty);
        self.g.seeds.push((n, STORED, None));
        self.g.dyn_fields.insert(f.name.clone(), n);
        Some(n)
    }

    /// The node of `place`, if it is a field of a dynamic type.
    pub(super) fn dyn_place(&mut self, place: &Expr) -> Option<usize> {
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        loop {
            match self.cx.ty.kind(t) {
                TyKind::Option(x, _) | TyKind::Shared(x) => t = *x,
                TyKind::Adt(d, _) => return self.dyn_field(*d, *index),
                _ => return None,
            }
        }
    }

    /// `x.key = v` on an `any`: the object may be one with a field of a dynamic type under any name.
    pub(super) fn any_store(&mut self, e: &Expr, args: &[Expr], to: To) {
        for (i, a) in args.iter().enumerate() {
            if i + 1 == args.len() {
                let k = self.g.any_stores.len() as u32;
                let n = self.g.node(Node::AnyStore(k), a.ty);
                self.value(a, To::Node(n, None));
                self.g.seeds.push((n, STORED, None));
                self.g.any_stores.push(n);
            } else {
                self.value(a, To::Flag(STORED, None));
            }
        }
        self.unknown(e, to);
    }
}

/// What is stored in a member of an `any` may be stored in each field.
pub(super) fn finish(g: &mut Graph) {
    let fields: Vec<usize> = g.dyn_fields.values().copied().collect();
    for n in fields {
        let stores: Vec<_> = g.any_stores.iter().map(|&s| (s, None)).collect();
        g.srcs[n].extend(stores);
    }
}

/// May something the graph can't trace be stored in node `n`, a field of a dynamic type? Not what a
/// conversion into the dynamic type makes (`Node::Dyn`), which says itself what it holds.
pub(in crate::ownership::local_async) fn untraced_field(
    cx: &crate::ctx::Ctx,
    g: &Graph,
    n: usize,
) -> bool {
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![n];
    while let Some(m) = work.pop() {
        if !seen.insert(m) || matches!(g.nodes[m], Node::Dyn(_) | Node::Lit(_)) {
            continue;
        }
        if g.unknown[m] || super::dynamic::untraced_seed(cx, g, m) {
            return true;
        }
        work.extend(g.srcs[m].iter().map(|&(s, _)| s));
    }
    false
}
