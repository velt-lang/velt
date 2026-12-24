//! The checked program as lowering a function may read it (#5249): by questions, as what is
//! known of its counted types (ask.rs). [`Whole::def`] is one definition; a fact, a set, a table or
//! a list has a method of its name. What gives everything there is of something says so:
//! `all`, [`Whole::program`].

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use velt_common::{std_hooks::HookSet, Span};
use velt_sema::hir::{
    CExport, CpuTargets, Decorator, DecoratorTarget, Def, DefId, DynMember, FnShape, FnWrapped,
    FreshClosure, ImplBound, ImplDef, ModuleState, ObjectViews, Program, ThisUse, TyId, TyTable,
};

#[derive(Clone, Copy)]
pub(super) struct Whole<'h>(&'h Program);

/// A set of the program.
pub(super) struct SetOf<'h, T>(&'h HashSet<T>);

/// A table of the program.
pub(super) struct TableOf<'h, K, V>(&'h HashMap<K, V>);

/// A list of the program.
pub(super) struct ListOf<'h, T>(&'h [T]);

// Derived, these would ask it of the elements too.
macro_rules! copies {
    ($($view:ident<$($p:ident),*>)*) => {$(
        impl<$($p),*> Clone for $view<'_, $($p),*> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<$($p),*> Copy for $view<'_, $($p),*> {}
    )*};
}
copies! { SetOf<T> TableOf<K, V> ListOf<T> }

/// The std hooks the program needs.
#[derive(Clone, Copy)]
pub(super) struct Hooks<'h>(&'h HookSet);

macro_rules! questions {
    (
        facts { $($fact:ident: $fact_ty:ty,)* }
        sets { $($set:ident: $elem:ty,)* }
        tables { $($table:ident: $key:ty => $value:ty,)* }
        lists { $($list:ident: $item:ty,)* }
    ) => {
        impl<'h> Whole<'h> {
            $(#[inline]
            pub(super) fn $fact(self) -> $fact_ty {
                self.0.$fact
            })*
            $(#[inline]
            pub(super) fn $set(self) -> SetOf<'h, $elem> {
                SetOf(&self.0.$set)
            })*
            $(#[inline]
            pub(super) fn $table(self) -> TableOf<'h, $key, $value> {
                TableOf(&self.0.$table)
            })*
            $(#[inline]
            pub(super) fn $list(self) -> ListOf<'h, $item> {
                ListOf(&self.0.$list)
            })*
        }
    };
}

questions! {
    facts {
        entry: Option<DefId>,
        code_writes_values: bool,
        null_proto_records: bool,
        record_fills: bool,
        any_impl: Option<u32>,
        unknown: Option<DefId>,
        object: Option<DefId>,
        function: Option<DefId>,
        array_methods_open: bool,
        generator_throw: bool,
        nothing_slots: bool,
        any_calls_throw: bool,
        proxy_field_errors: bool,
        any_generators: bool,
        c_callbacks: bool,
    }
    sets {
        assigned_objects: DefId,
        unset_fields: (DefId, u32),
        freezable: DefId,
        disposed_explicitly: DefId,
        changes_held: DefId,
        runs_code: DefId,
        code_written: DefId,
        weak_crossed: DefId,
        super_calls: Span,
        generic_dyn_methods: String,
        arg_free_generic_fns: DefId,
        lock_free_callbacks: DefId,
        unchecked: DefId,
    }
    tables {
        anon_shapes: Vec<(String, TyId, bool, bool)> => DefId,
        union_shapes: Vec<TyId> => DefId,
        fn_shapes: Span => FnShape,
        type_ops: TyId => TyId,
        upcasts: DefId => Vec<DefId>,
        upcast_impls: u32 => Vec<u32>,
        cpu_targets: DefId => CpuTargets,
        type_names: TyId => String,
        fresh_closures: DefId => FreshClosure,
        fn_wrappers: DefId => FnWrapped,
        extension_impls: u32 => Vec<ImplBound>,
        dyn_bounds: DefId => Vec<(DefId, Vec<TyId>)>,
        generated: (DefId, Vec<TyId>) => DefId,
        decorators: DecoratorTarget => Vec<Decorator>,
    }
    lists {
        counted_objects: TyId,
        any_call_names: String,
        added_keys: String,
        extra_keys: DefId,
        extra_sources: TyId,
        source_members: (DefId, ThisUse),
        any_fn_views: DefId,
        c_exports: CExport,
        key_orders: (DefId, Vec<u32>),
        literal_orders: (Span, Vec<u32>),
        arrow_defaults: (Span, u32, DefId),
    }
}

impl<'h> Whole<'h> {
    pub(super) fn new(program: &'h Program) -> Self {
        Whole(program)
    }

    /// The whole program, for what is worked out of all of it.
    pub(super) fn program(self) -> &'h Program {
        self.0
    }

    #[inline]
    pub(super) fn def(self, d: DefId) -> &'h Def {
        self.0.def(d)
    }

    /// The implementation `index`.
    #[inline]
    pub(super) fn imp(self, index: u32) -> &'h ImplDef {
        &self.0.impls[index as usize]
    }

    /// Sema's types.
    pub(super) fn types(self) -> &'h TyTable {
        &self.0.types
    }

    pub(super) fn hooks_demanded(self) -> Hooks<'h> {
        Hooks(&self.0.hooks_demanded)
    }

    pub(super) fn module_state(self) -> Option<&'h ModuleState> {
        self.0.module_state.as_ref()
    }

    pub(super) fn object_views(self) -> &'h ObjectViews {
        &self.0.object_views
    }

    pub(super) fn dyn_members(self) -> Option<TableOf<'h, DefId, Vec<DynMember>>> {
        self.0.dyn_members.as_ref().map(TableOf)
    }

    /// The functions the program can reach, `None` when sema didn't say.
    pub(super) fn live(self) -> Option<SetOf<'h, DefId>> {
        self.0.live.as_ref().map(SetOf)
    }

    /// Every definition, by id.
    pub(super) fn all_defs(self) -> &'h [Def] {
        &self.0.defs
    }

    /// Every implementation, by index.
    pub(super) fn all_impls(self) -> &'h [ImplDef] {
        &self.0.impls
    }
}

impl<'h, T: Eq + Hash> SetOf<'h, T> {
    #[inline]
    pub(super) fn contains<Q: Eq + Hash + ?Sized>(self, t: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        self.0.contains(t)
    }

    pub(super) fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn all(self) -> std::collections::hash_set::Iter<'h, T> {
        self.0.iter()
    }
}

impl<'h, K: Eq + Hash, V> TableOf<'h, K, V> {
    #[inline]
    pub(super) fn get<Q: Eq + Hash + ?Sized>(self, k: &Q) -> Option<&'h V>
    where
        K: std::borrow::Borrow<Q>,
    {
        self.0.get(k)
    }

    pub(super) fn contains_key<Q: Eq + Hash + ?Sized>(self, k: &Q) -> bool
    where
        K: std::borrow::Borrow<Q>,
    {
        self.0.contains_key(k)
    }

    pub(super) fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn all(self) -> std::collections::hash_map::Iter<'h, K, V> {
        self.0.iter()
    }
}

impl<'h, T> ListOf<'h, T> {
    pub(super) fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn all(self) -> &'h [T] {
        self.0
    }
}

impl<T: PartialEq> ListOf<'_, T> {
    pub(super) fn contains(self, t: &T) -> bool {
        self.0.contains(t)
    }
}

impl<T: Ord> ListOf<'_, T> {
    /// Does a list sema sorted hold `t`?
    pub(super) fn sorted_has(self, t: &T) -> bool {
        self.0.binary_search(t).is_ok()
    }
}

impl Hooks<'_> {
    #[inline]
    pub(super) fn contains(self, index: usize) -> bool {
        self.0.contains(index)
    }
}
