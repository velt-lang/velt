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

use super::record::{self, Said, Say};

#[derive(Clone, Copy)]
pub(super) struct Whole<'h>(&'h Program);

/// A set of the program.
pub(super) struct SetOf<'h, T>(&'static str, &'h HashSet<T>);

/// A table of the program.
pub(super) struct TableOf<'h, K, V>(&'static str, &'h HashMap<K, V>);

/// A table of the program by implementation (`Program::impls`), whose numbers are the program's.
pub(super) struct ImplTable<'h, V>(&'static str, &'h HashMap<u32, V>);

/// A list of the program.
pub(super) struct ListOf<'h, T>(&'static str, &'h [T]);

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
copies! { SetOf<T> TableOf<K, V> ImplTable<V> ListOf<T> }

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
                record::asked(stringify!($fact), || ().say(), || self.0.$fact.say());
                self.0.$fact
            })*
            $(#[inline]
            pub(super) fn $set(self) -> SetOf<'h, $elem> {
                SetOf(stringify!($set), &self.0.$set)
            })*
            $(#[inline]
            pub(super) fn $table(self) -> TableOf<'h, $key, $value> {
                TableOf(stringify!($table), &self.0.$table)
            })*
            $(#[inline]
            pub(super) fn $list(self) -> ListOf<'h, $item> {
                ListOf(stringify!($list), &self.0.$list)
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
        unknown: Option<DefId>,
        object: Option<DefId>,
        function: Option<DefId>,
        array_methods_open: bool,
        generator_throw: bool,
        nothing_slots: bool,
        any_calls_throw: bool,
        proxy_field_errors: bool,
        any_generators: bool,
        closes_delegates: bool,
        c_callbacks: bool,
        void_members_kept: bool,
    }
    sets {
        assigned_objects: DefId,
        unset_fields: (DefId, u32),
        kept_closures: DefId,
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
        cpu_targets: DefId => CpuTargets,
        type_names: TyId => String,
        fresh_closures: DefId => FreshClosure,
        fn_wrappers: DefId => FnWrapped,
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
        any_rejecting: TyId,
        source_members: (DefId, ThisUse),
        symbol_members: (String, DefId),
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
    #[track_caller]
    pub(super) fn program(self) -> &'h Program {
        record::own("the whole program");
        self.0
    }

    #[inline(always)]
    pub(super) fn def(self, d: DefId) -> &'h Def {
        record::asked("def", || d.say(), || Said::Content(d, false));
        self.0.def(d)
    }

    /// `Program::any_impl`.
    #[inline]
    pub(super) fn any_impl(self) -> Option<u32> {
        let of = |i: &u32| Said::Imp(*i);
        record::asked(
            "any_impl",
            || ().say(),
            || Said::List(self.0.any_impl.iter().map(of).collect()),
        );
        self.0.any_impl
    }

    #[inline]
    pub(super) fn upcast_impls(self) -> ImplTable<'h, Vec<u32>> {
        ImplTable("upcast_impls", &self.0.upcast_impls)
    }

    #[inline]
    pub(super) fn extension_impls(self) -> ImplTable<'h, Vec<ImplBound>> {
        ImplTable("extension_impls", &self.0.extension_impls)
    }

    /// The implementation `index`.
    #[inline]
    pub(super) fn imp(self, index: u32) -> &'h ImplDef {
        let i = &self.0.impls[index as usize];
        record::asked("imp", || Said::Imp(index), || ().say());
        i
    }

    pub(super) fn is_entry(self, d: DefId) -> bool {
        record::answer("entry", d, || self.0.entry == Some(d))
    }

    /// Sema's types.
    pub(super) fn types(self) -> &'h TyTable {
        &self.0.types
    }

    pub(super) fn hooks_demanded(self) -> Hooks<'h> {
        Hooks(&self.0.hooks_demanded)
    }

    #[track_caller]
    pub(super) fn module_state(self) -> Option<&'h ModuleState> {
        match self.0.module_state {
            Some(_) => record::own("module_state"),
            None => record::asked("module_state", || ().say(), || false.say()),
        }
        self.0.module_state.as_ref()
    }

    #[track_caller]
    pub(super) fn object_views(self) -> &'h ObjectViews {
        record::own("object_views");
        &self.0.object_views
    }

    pub(super) fn dyn_members(self) -> Option<TableOf<'h, DefId, Vec<DynMember>>> {
        let some = self.0.dyn_members.is_some();
        record::asked("dyn_members", || ().say(), || some.say());
        self.0
            .dyn_members
            .as_ref()
            .map(|t| TableOf("dyn_members", t))
    }

    /// The functions the program can reach, `None` when sema didn't say.
    pub(super) fn live(self) -> Option<SetOf<'h, DefId>> {
        self.0.live.as_ref().map(|s| SetOf("live", s))
    }

    /// `Program::c_exports[index]`.
    pub(super) fn c_export(self, index: u32) -> &'h CExport {
        let e = &self.0.c_exports[index as usize];
        record::asked(
            "c_export",
            || (&e.name, e.def).say(),
            || format!("{:?} {:?}", e.params, e.ret).say(),
        );
        e
    }

    /// Every definition, by id.
    #[track_caller]
    pub(super) fn all_defs(self) -> &'h [Def] {
        record::own("every definition");
        &self.0.defs
    }

    /// Can definition `d` be an entry of std's prebuilt object (`velt_sema::entries`)?
    pub(super) fn is_object_entry(self, d: DefId) -> bool {
        velt_sema::entries::is_entry(self.0, d)
    }

    /// Does the program call functions of std's prebuilt object (`Program::entries`)?
    pub(super) fn calls_object(self) -> bool {
        !self.0.entries.is_empty()
    }

    /// The facts of a program std's prebuilt object notes, where the program calls it.
    pub(super) fn entry_facts(self) -> &'h [String] {
        &self.0.entry_facts
    }

    /// Is definition `d` a function of std the program calls in std's prebuilt object
    /// (`Program::entries`), and is it passed its caller's call site?
    pub(super) fn entry_of(self, d: DefId) -> Option<bool> {
        self.0.entries.get(&d).copied()
    }

    /// Every implementation, by index.
    #[track_caller]
    pub(super) fn all_impls(self) -> &'h [ImplDef] {
        record::own("every implementation");
        &self.0.impls
    }
}

impl<'h, T: Eq + Hash> SetOf<'h, T> {
    #[inline]
    pub(super) fn contains<Q: Eq + Hash + Say + ?Sized>(self, t: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        let yes = self.1.contains(t);
        record::asked(self.0, || t.say(), || yes.say());
        yes
    }

    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }

    #[track_caller]
    pub(super) fn all(self) -> std::collections::hash_set::Iter<'h, T> {
        record::own(self.0);
        self.1.iter()
    }
}

impl<'h, K: Eq + Hash, V> TableOf<'h, K, V> {
    #[inline]
    #[track_caller]
    pub(super) fn get<Q: Eq + Hash + Say + ?Sized>(self, k: &Q) -> Option<&'h V>
    where
        K: std::borrow::Borrow<Q>,
    {
        let v = self.1.get(k);
        // What it has is the program's; that it has none is an answer.
        match v {
            Some(_) => record::own(self.0),
            None => record::asked(self.0, || k.say(), || false.say()),
        }
        v
    }

    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }

    #[track_caller]
    pub(super) fn all(self) -> std::collections::hash_map::Iter<'h, K, V> {
        record::own(self.0);
        self.1.iter()
    }
}

impl<'h, V> ImplTable<'h, V> {
    #[track_caller]
    pub(super) fn get(self, imp: &u32) -> Option<&'h V> {
        let v = self.1.get(imp);
        match v {
            Some(_) => record::own(self.0),
            None => record::asked(self.0, || Said::Imp(*imp), || false.say()),
        }
        v
    }

    pub(super) fn contains_key(self, imp: &u32) -> bool {
        let yes = self.1.contains_key(imp);
        record::asked(self.0, || Said::Imp(*imp), || yes.say());
        yes
    }

    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }
}

impl<'h, T> ListOf<'h, T> {
    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }

    #[track_caller]
    pub(super) fn all(self) -> &'h [T] {
        record::own(self.0);
        self.1
    }
}

impl<T: PartialEq + Say> ListOf<'_, T> {
    pub(super) fn contains(self, t: &T) -> bool {
        let yes = self.1.contains(t);
        record::asked(self.0, || t.say(), || yes.say());
        yes
    }
}

impl<T: Ord + Say> ListOf<'_, T> {
    /// Does a list sema sorted hold `t`?
    pub(super) fn sorted_has(self, t: &T) -> bool {
        let yes = self.1.binary_search(t).is_ok();
        record::asked(self.0, || t.say(), || yes.say());
        yes
    }
}

impl Hooks<'_> {
    #[inline]
    pub(super) fn contains(self, index: usize) -> bool {
        let yes = self.0.contains(index);
        record::asked("hooks_demanded", || index.say(), || yes.say());
        yes
    }
}
