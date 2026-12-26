//! The classes a value of which may be a proxy or a view, by which a field's read or write runs a
//! trap. Lowering tests the values of these classes alone (`Cx::proxiable`), and by one set for a
//! whole pass, so the same set says here what may throw. A pass that finds more of them is followed
//! by another, for which the answers are found again.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, Def, DefId, Program, TyKind};

use super::CanThrow;
use crate::lower::record::Overview;
use crate::lower::Cx;

/// The classes of `p` that no proxy stands in for: those whose hierarchy starts at none of `roots`.
pub(super) fn never_proxies(p: &Program, roots: &BTreeSet<DefId>) -> FxHashSet<DefId> {
    let base = |d: DefId| match p.def(d) {
        Def::Adt(a) => a.base.and_then(|b| match p.types.kind(b) {
            TyKind::Adt(b, _) => Some(*b),
            _ => None,
        }),
        _ => None,
    };
    (0..p.defs.len() as u32)
        .map(DefId)
        .filter(|&d| matches!(p.def(d), Def::Adt(a) if a.kind == AdtKind::Class))
        .filter(|&d| {
            let root = std::iter::successors(Some(d), |&d| base(d)).last();
            root.is_none_or(|r| !roots.contains(&r))
        })
        .collect()
}

/// Is `f`, the function `d`, the constructor of its class? Its `this` is no proxy
/// (`FnLower::is_new_this`).
pub(super) fn constructs(p: &Program, d: DefId, f: &hir::FnDef) -> bool {
    f.self_ty.is_some_and(|t| match p.types.kind(t) {
        TyKind::Adt(c, _) => matches!(p.def(*c), Def::Adt(a) if a.ctor == Some(d)),
        _ => false,
    })
}

impl Cx<'_> {
    /// The roots of the hierarchies a value of which may be a proxy in this pass.
    pub(super) fn proxied_roots(&self, o: Overview<'_>) -> BTreeSet<DefId> {
        self.boxing.proxy_roots.all(o).copied().collect()
    }

    /// Takes over the answers `c` of the pass before, unless it found more classes a proxy may
    /// stand in for.
    pub(in crate::lower) fn take_can_throw(&mut self, c: Option<std::rc::Rc<CanThrow>>) {
        let roots = self.proxied_roots(crate::lower::record::between());
        self.can_throw = c.filter(|c| c.roots == roots);
    }
}
