//! What each set of the counted types may hold. A pass puts a type where its kind belongs: a class
//! into `Boxing::roots` by its hierarchy, an object type into `Boxing::boxes`. A seed (seed.rs) only
//! has names, and an edit can change what a name is: an object literal is a struct while its methods
//! don't use `this`, and a class once one does, under one name. A class in `boxes` was released
//! as no code allocates it. So a name is taken into a set only when what it names now belongs there,
//! and a debug compiler asks the same of every finished set.

use std::collections::BTreeSet;

use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use super::{Boxing, Set, Sorted};
use crate::lower::{ice, record, Cx};

/// What a set of types holds.
#[derive(Clone, Copy, Debug)]
pub(super) enum Holds {
    Any,
    /// What is counted as a box: arrays, tuples and object types.
    Boxed,
    /// The same, and classes.
    Counted,
    Class,
    Iface,
    Array,
    Tuple,
    /// The prelude's `Record<string, V>`.
    Record,
    Function,
    /// An object type that may be a proxy.
    Proxiable,
    /// An object type: a function with its overload set.
    Object,
}

/// What a set of definitions holds.
#[derive(Clone, Copy, Debug)]
pub(super) enum HoldsDefs {
    /// The root classes of hierarchies.
    Roots,
    Ifaces,
}

impl Cx<'_> {
    /// Does type `t` belong in a set that holds `what`?
    pub(super) fn belongs(&self, t: TyId, what: Holds) -> bool {
        let t = self.ph_rep(t);
        let kind = self.raw_kind(t);
        let object = |anon_only: bool| match kind {
            TyKind::Adt(d, _) => match self.hir.def(*d) {
                Def::Adt(a) => a.kind == AdtKind::Anon || !anon_only && a.kind != AdtKind::Class,
                _ => false,
            },
            _ => false,
        };
        match what {
            Holds::Any => true,
            // A struct with C's layout is never counted, and a lock never shared
            // (`close_share`).
            Holds::Boxed => match kind {
                TyKind::Array(_) | TyKind::Tuple(_) => true,
                _ => object(false) && !self.c_struct(t) && !self.is_lock(t),
            },
            Holds::Counted => self.is_class(t) || self.belongs(t, Holds::Boxed),
            Holds::Class => self.is_class(t),
            Holds::Iface => matches!(kind, TyKind::Dyn(..)),
            Holds::Array => matches!(kind, TyKind::Array(_)),
            Holds::Tuple => matches!(kind, TyKind::Tuple(_)),
            Holds::Record => self.view_record_value(t).is_some(),
            Holds::Function => matches!(kind, TyKind::FnPtr { .. } | TyKind::Closure(_)),
            Holds::Proxiable => object(true) && !self.is_function_object(t),
            Holds::Object => object(false),
        }
    }

    /// The names of the program's types whose objects keep extra keys (`CountedSeed::keeping`);
    /// those made around a placeholder of an earlier pass left out, as in `known_names`.
    pub(super) fn keeping_types(&self) -> BTreeSet<String> {
        if self.hir.extra_keys().is_empty() {
            return BTreeSet::new();
        }
        let stale = self.stale_ph_types();
        let types = (0..self.types.len()).filter(|&i| !stale.get(i).copied().unwrap_or(true));
        // (A placeholder of this pass is no object type.)
        let keeps = |t: &TyId| {
            !self.is_ph(*t)
                && matches!(self.raw_kind(*t), TyKind::Adt(d, _) if self.keeps_extras(*d))
        };
        (types.map(|i| TyId(i as u32)).filter(keeps))
            .map(|t| self.type_key(t))
            .collect()
    }

    /// Does definition `d` belong in a set that holds `what`?
    pub(super) fn def_belongs(&self, d: DefId, what: HoldsDefs) -> bool {
        match (what, self.hir.def(d)) {
            (HoldsDefs::Roots, Def::Adt(a)) => a.kind == AdtKind::Class && a.base.is_none(),
            (HoldsDefs::Ifaces, Def::Interface(_)) => true,
            _ => false,
        }
    }

    /// In a debug compiler: every set of `b`, whose pass closed, holds what it is for.
    pub(in crate::lower) fn check_set_kinds(&self, b: &Boxing) {
        if !cfg!(debug_assertions) {
            return;
        }
        if let Some((set, name)) = self.misplaced(b) {
            ice(format_args!("`{name}` is in the counted set `{set}`"));
        }
    }

    /// A type or class of `b` that is in a set it doesn't belong in: the set, and its name.
    pub(super) fn misplaced(&self, b: &Boxing) -> Option<(&'static str, String)> {
        let sets: [(&'static str, &Set<TyId>, Holds); 13] = [
            ("boxes", &b.boxes, Holds::Boxed),
            ("identity_dyns", &b.identity_dyns, Holds::Iface),
            ("transferred", &b.transferred, Holds::Counted),
            ("weak", &b.weak, Holds::Counted),
            ("direct_fns", &b.direct_fns, Holds::Function),
            ("proxy_types", &b.proxy_types, Holds::Proxiable),
            ("array_views", &b.array_views, Holds::Array),
            ("record_views", &b.record_views, Holds::Record),
            ("record_shaped", &b.record_shaped, Holds::Record),
            ("tuple_views", &b.tuple_views, Holds::Tuple),
            ("frozen_arrays", &b.frozen_arrays, Holds::Array),
            ("lock_boxes", &b.lock_boxes, Holds::Boxed),
            ("lock_values", &b.lock_values, Holds::Any),
        ];
        for (name, set, what) in sets {
            if let Some(&t) = set
                .all(record::between())
                .find(|&&t| !self.belongs(t, what))
            {
                return Some((name, self.type_key(t)));
            }
        }
        let fns: &Sorted<TyId> = &b.set_fns;
        if let Some(&t) = fns
            .all(record::between())
            .find(|&&t| !self.belongs(t, Holds::Object))
        {
            return Some(("set_fns", self.type_key(t)));
        }
        let defs: [(&'static str, &Set<DefId>, HoldsDefs); 7] = [
            ("roots", &b.roots, HoldsDefs::Roots),
            ("lock_roots", &b.lock_roots, HoldsDefs::Roots),
            ("weak_roots", &b.weak_roots, HoldsDefs::Roots),
            ("weak_graph_roots", &b.weak_graph_roots, HoldsDefs::Roots),
            ("proxy_roots", &b.proxy_roots, HoldsDefs::Roots),
            ("any_held", &b.any_held, HoldsDefs::Roots),
            ("dyn_to_any", &b.dyn_to_any, HoldsDefs::Ifaces),
        ];
        for (name, set, what) in defs {
            if let Some(&d) = set
                .all(record::between())
                .find(|&&d| !self.def_belongs(d, what))
            {
                return Some((name, self.def_name(d)));
            }
        }
        None
    }
}
