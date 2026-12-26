//! Whether a closure's environment may lead back to itself: an arrow in a class field captured the
//! object whose field it is. A copy of such an environment ends at the transfer map's answer.

use velt_sema::hir::{DefId, PassMode, TyKind};

use crate::lower::FnLower;

/// Whether an environment may lead back to itself (`FnLower::env_way_back`).
pub(in crate::lower) enum WayBack {
    Never,
    /// Where one of these fields, dynamic values, holds an object.
    Objects(Vec<u32>),
    Maybe,
    /// Only through its properties (any_fn_props.rs), when it has some: std's entries stand in its
    /// header then, before its own (std/lang/hooks/fn_props_env.velt).
    Props,
}

impl FnLower<'_, '_> {
    /// Whether an environment of closure `def` may lead back to itself, so that a copy of it is
    /// looked up in the transfer map (else the copy goes round without end).
    ///
    /// What a closure captured was there before it, so on the way back is a place something was
    /// stored in later: a field, an element, a captured variable's cell. The environment before
    /// that place on the way round captured an object that holds it, and is the one that says
    /// yes: a function captured as it is says nothing (its own environment does), a dynamic
    /// value only where it holds an object. In a program with calls of a function in
    /// `shared(...)`, which copy its environment, every one is looked up.
    pub(in crate::lower) fn env_way_back(&mut self, def: DefId) -> WayBack {
        // A function with properties is such a place too (any_fn_props.rs).
        let props = self.cx.boxing.fn_props.get();
        if self.cx.boxing.shared_fns.get() {
            return WayBack::Maybe;
        }
        for (_, t) in self.cell_captures(def) {
            if self.cx.reaches_fn(t) {
                return WayBack::Maybe;
            }
        }
        let mut dynamic = vec![];
        for (field, mode, t) in self.value_captures(def) {
            if mode != PassMode::Owned || !self.cx.reaches_fn(t) {
                continue;
            }
            let mut inner = t;
            while let TyKind::Option(x, _) = self.cx.kind(inner) {
                inner = x;
            }
            match self.cx.kind(inner) {
                TyKind::FnPtr { .. } | TyKind::Closure(_) if !props => {}
                _ if self.cx.is_dynamic(t) && !props => dynamic.push(field),
                _ => return WayBack::Maybe,
            }
        }
        match dynamic.is_empty() {
            true if props => WayBack::Props,
            true => WayBack::Never,
            false => WayBack::Objects(dynamic),
        }
    }
}
