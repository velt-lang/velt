//! Whether a closure's environment may lead back to itself: an arrow in a class field captured the
//! object whose field it is. A copy of such an environment ends at the transfer map's answer.

use velt_sema::hir::{DefId, PassMode, TyId, TyKind};

use crate::lower::{Cx, FnLower};
use crate::vir::Place;

/// Whether an environment may lead back to itself (`FnLower::env_way_back`).
pub(in crate::lower) enum WayBack {
    Never,
    /// Where one of these fields, dynamic values, holds an object.
    Objects(Vec<u32>),
    Maybe,
    /// Only through its properties (any_fn_props.rs), when it has some: std's entries stand in its
    /// header then, before its own (std/lang/hooks/fn_props_env.velt).
    Props,
    /// No, but it may be reached twice, and is one function then (`known_twice`). Once where it
    /// is all that is transferred (`FnLower::xfer_is_fn`): nothing it captured leads to a function.
    Twice,
}

impl Cx<'_> {
    /// Where a value of `t` holds a function, when its type has one place for one and no more: the
    /// fields on the way there, each with its type (none: it is the function itself). Not where a
    /// subclass, a proxy, an optional value, an element or a dynamic value may hold another.
    pub(in crate::lower) fn one_fn_place(&mut self, mut t: TyId) -> Option<Vec<(u32, TyId)>> {
        if self.has_proxies() {
            return None;
        }
        let mut path: Vec<(u32, TyId)> = vec![];
        loop {
            match self.kind(t) {
                TyKind::Closure(_) | TyKind::FnPtr { .. } => return Some(path),
                TyKind::Adt(d, _) if self.is_object(t) && !self.has_subclasses(d) => {}
                _ => return None,
            }
            // A type that holds itself has more places than its fields say.
            if path.len() > 4 {
                return None;
            }
            let parts = self.part_types(t);
            let mut fns = (0u32..).zip(parts).filter(|p| self.reaches_fn(p.1));
            let one = fns.next()?;
            if fns.next().is_some() {
                return None;
            }
            path.push(one);
            t = one.1;
        }
    }
}

impl FnLower<'_, '_> {
    /// The start of the transfer of the value of type `ty` at `place`, from its root: where it holds
    /// one function and no more, that one is known (std's `FN`).
    pub(in crate::lower) fn xfer_begin_root(&mut self, place: &Place, ty: TyId) {
        let Some(path) = self.cx.one_fn_place(ty) else {
            return self.xfer_begin();
        };
        let mut at = (place.clone(), ty);
        for (field, inner) in path {
            at = (self.field_place(&at.0, at.1, field), inner);
        }
        let (env, _) = self.closure_env(&at.0);
        self.xfer_begin_fn(env);
    }

    /// How a copy of an environment of closure `def` is looked up in the transfer map: where it may
    /// lead back to itself ([`Self::env_ring`]), or is one function there too when it is given twice
    /// ([`Self::known_twice`]).
    pub(in crate::lower) fn env_way_back(&mut self, def: DefId) -> WayBack {
        let ring = self.env_ring(def);
        if matches!(ring, WayBack::Maybe) || !self.known_twice(def) {
            return ring;
        }
        // A function with properties leads to them, a proxy of any type to its handler.
        let leads = !matches!(ring, WayBack::Never)
            || self.cx.boxing.fn_props.get()
            || self.cx.has_proxies()
            || (self.value_captures(def).iter()).any(|c| self.cx.reaches_fn(c.2));
        match leads {
            true => WayBack::Maybe,
            false => WayBack::Twice,
        }
    }

    /// Whether an environment of closure `def` may lead back to itself, so that a copy of it is
    /// looked up in the transfer map (else the copy goes round without end).
    ///
    /// What a closure captured was there before it, so on the way back is a place something was
    /// stored in later: a field, an element, a captured variable's cell. The environment before
    /// that place on the way round captured an object that holds it, and is the one that says
    /// yes: a function captured as it is says nothing (its own environment does), a dynamic
    /// value only where it holds an object. In a program with calls of a function in
    /// `shared(...)`, which copy its environment, every one is looked up.
    pub(in crate::lower) fn env_ring(&mut self, def: DefId) -> WayBack {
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

    /// Is an environment of closure `def` given twice one there too: it keeps a variable the function
    /// changes, or tells the function from others (`===`)?
    pub(in crate::lower) fn known_twice(&mut self, def: DefId) -> bool {
        self.cx.fn_identity() || self.cx.fn_def(def).captures.is_empty() || self.keeps_changed(def)
    }

    /// Does closure `def` change a variable its environment holds itself? One in a cell is
    /// copied once by its cell's own lookup (`own_cell`).
    pub(in crate::lower) fn keeps_changed(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        f.captures.iter().any(|c| {
            let l = &f.body.locals[c.inner.0 as usize];
            let held = matches!(c.mode, PassMode::Copy | PassMode::Owned);
            held && l.mutable && !l.boxed && !l.weak
        })
    }
}
