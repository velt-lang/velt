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

use super::ask::ask_set;
use super::keep::Unsay;
use super::record::{self, Overview, Said, Say};

#[derive(Clone, Copy)]
pub(super) struct Whole<'h>(&'h Program);

/// A set of the program.
pub(super) struct SetOf<'h, T>(&'static str, &'h HashSet<T>);

/// A set of definitions: what sema found out about each, which counts as a part of the definition.
/// Whether it has one is the question "def" about that one, whose answer has it
/// (`velt_sema::Digests::of`).
#[derive(Clone, Copy)]
pub(super) struct DefSet<'h>(&'static str, &'h HashSet<DefId>);

/// A table by definition, as [`DefSet`].
pub(super) struct DefTable<'h, V>(&'h HashMap<DefId, V>);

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
copies! { DefTable<V> SetOf<T> TableOf<K, V> ImplTable<V> ListOf<T> }

/// Which conversions make views (`Program::object_views`).
#[derive(Clone, Copy)]
pub(super) struct Views<'h>(&'h ObjectViews);

/// The std hooks the program needs.
#[derive(Clone, Copy)]
pub(super) struct Hooks<'h>(&'h HookSet);

macro_rules! questions {
    (
        defs { $($flag:ident,)* }
        def_tables { $($of_def:ident: $has:ty,)* }
        facts { $($fact:ident: $fact_ty:ty,)* }
        sets { $($set:ident: $elem:ty,)* }
        tables { $($table:ident: $key:ty => $value:ty,)* }
        lists { $($list:ident: $item:ty,)* }
    ) => {
        impl<'h> Whole<'h> {
            $(#[inline]
            pub(super) fn $flag(self) -> DefSet<'h> {
                DefSet(stringify!($flag), &self.0.$flag)
            })*
            $(#[inline]
            pub(super) fn $of_def(self) -> DefTable<'h, $has> {
                DefTable(&self.0.$of_def)
            })*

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

            /// The answer of the fact, set, table or list `what` about `of`, asked again
            /// (again.rs).
            pub(super) fn ask_table(self, what: &str, of: &Said) -> Option<Said> {
                match what {
                    $(stringify!($flag) => {
                        <()>::unsay(of).map(|()| self.0.$flag.is_empty().say())
                    })*
                    $(stringify!($fact) => <()>::unsay(of).map(|()| self.$fact().say()),)*
                    $(stringify!($set) => self.$set().ask(of),)*
                    $(stringify!($table) => self.$table().ask(of),)*
                    $(stringify!($list) => self.$list().ask(of),)*
                    "any_impl" => <()>::unsay(of).map(|()| Said::List(
                        self.0.any_impl.iter().map(|i| Said::Imp(*i)).collect(),
                    )),
                    "super_calls" => Span::unsay(of).map(|at| self.super_calls_of(at)),
                    "live" => self.live().and_then(|s| s.ask(of)),
                    "c_export" => {
                        let (name, def) = <(String, DefId)>::unsay(of)?;
                        let mut all = self.0.c_exports.iter();
                        let e = all.find(|e| e.name == name && e.def == def)?;
                        Some(format!("{:?} {:?}", e.params, e.ret).say())
                    }
                    "upcast_impls" => self.upcast_impls().ask(of),
                    "extension_impls" => self.extension_impls().ask(of),
                    _ => self.object_views().ask(what, of),
                }
            }
        }
    };
}

questions! {
    defs {
        assigned_objects,
        kept_closures,
        freezable,
        disposed_explicitly,
        changes_held,
        runs_code,
        code_written,
        weak_crossed,
        arg_free_generic_fns,
        lock_free_callbacks,
        unchecked,
    }
    def_tables {
        upcasts: Vec<DefId>,
        cpu_targets: CpuTargets,
        fresh_closures: FreshClosure,
        fn_wrappers: FnWrapped,
        dyn_bounds: Vec<(DefId, Vec<TyId>)>,
    }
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
        refusals_caught: bool,
        proxy_field_errors: bool,
        any_generators: bool,
        any_generator_casts: bool,
        closes_delegates: bool,
        gives_cause: bool,
        c_callbacks: bool,
        void_members_kept: bool,
        own_object_changes: bool,
    }
    sets {
        unset_fields: (DefId, u32),
        generic_dyn_methods: String,
    }
    tables {
        anon_shapes: Vec<(String, TyId, bool, bool)> => DefId,
        union_shapes: Vec<TyId> => DefId,
        fn_shapes: Span => FnShape,
        type_ops: TyId => TyId,
        closure_changes: DefId => (bool, Vec<(String, Span)>),
        type_names: TyId => String,
        generated: (DefId, Vec<TyId>) => DefId,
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

    /// Works out what sema says of definitions, for the answers to "def".
    pub(super) fn digests(
        self,
        names: std::rc::Rc<velt_sema::ModuleNames>,
        files: impl velt_sema::Files + 'h,
    ) -> velt_sema::Digests<'h> {
        velt_sema::Digests::new(self.0, names, files)
    }

    /// The whole program, for what is worked out of all of it.
    pub(super) fn program(self, _: Overview<'_>) -> &'h Program {
        self.0
    }

    #[inline(always)]
    pub(super) fn def(self, d: DefId) -> &'h Def {
        record::asked("def", || d.say(), || Said::Content(d));
        self.0.def(d)
    }

    /// The compile-time decorators of every target.
    pub(super) fn all_decorators(
        self,
        _: Overview<'_>,
    ) -> std::collections::hash_map::Iter<'h, DecoratorTarget, Vec<Decorator>> {
        self.0.decorators.iter()
    }

    /// The compile-time decorators of `d`, as [`DefTable`].
    #[inline]
    pub(super) fn decorators_of(self, d: DefId) -> &'h [Decorator] {
        record::asked("def", || d.say(), || Said::Content(d));
        let all = self.0.decorators.get(&DecoratorTarget::Def(d));
        all.map_or(&[], Vec::as_slice)
    }

    /// Is the call at `at` a `super.m()`? The question is where its file has any: one for all calls
    /// of a file, as each call lowered asks.
    pub(super) fn super_call(self, at: Span) -> bool {
        let of = Span { lo: 0, hi: 0, ..at };
        record::asked("super_calls", || of.say(), || self.super_calls_of(of));
        self.0.super_calls.contains(&at)
    }

    /// Where the file of `f` has `super.m()`, in order.
    fn super_calls_of(self, f: Span) -> Said {
        let all = self.0.super_calls.iter().filter(|s| s.file == f.file);
        let mut all: Vec<_> = all.map(|s| (s.lo, s.hi)).collect();
        all.sort_unstable();
        format!("{all:?}").say()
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
        record::answer("entry", d, |_| self.0.entry == Some(d))
    }

    /// Sema's types.
    pub(super) fn types(self) -> &'h TyTable {
        &self.0.types
    }

    pub(super) fn hooks_demanded(self) -> Hooks<'h> {
        Hooks(&self.0.hooks_demanded)
    }

    /// Whether the program has module state.
    pub(super) fn has_module_state(self) -> bool {
        let some = self.0.module_state.is_some();
        record::asked("module_state", || ().say(), || some.say());
        some
    }

    /// Does the module state name declared function `d` (`ModuleState::fns`)?
    pub(super) fn module_state_fn(self, d: DefId) -> bool {
        let named = (self.0.module_state.as_ref()).is_some_and(|m| m.fns.binary_search(&d).is_ok());
        record::asked("module_state_fn", || d.say(), || named.say());
        named
    }

    /// Is slot `slot` one of a `workers.process` module's (`ModuleState::process`)?
    pub(super) fn process_slot(self, slot: u32) -> bool {
        let state = self.0.module_state.as_ref();
        let process = state.is_some_and(|m| m.process.binary_search(&slot).is_ok());
        record::asked("process_slot", || slot.say(), || process.say());
        process
    }

    /// All of it, for what is made of the whole of it: every build makes that.
    #[track_caller]
    pub(super) fn module_state(self) -> Option<&'h ModuleState> {
        match self.0.module_state {
            Some(_) => record::own("module_state"),
            None => record::asked("module_state", || ().say(), || false.say()),
        }
        self.0.module_state.as_ref()
    }

    pub(super) fn object_views(self) -> Views<'h> {
        Views(&self.0.object_views)
    }

    pub(super) fn dyn_members(self) -> Option<TableOf<'h, DefId, Vec<DynMember>>> {
        let some = self.0.dyn_members.is_some();
        record::asked("dyn_members_known", || ().say(), || some.say());
        self.0
            .dyn_members
            .as_ref()
            .map(|t| TableOf("dyn_members", t))
    }

    /// The functions the program can reach, `None` when sema didn't say.
    pub(super) fn live(self) -> Option<SetOf<'h, DefId>> {
        self.0.live.as_ref().map(|s| SetOf("live", s))
    }

    /// The names of the program's type aliases, by sema's number: of what has a number, as
    /// [`Self::digests`] are.
    pub(super) fn alias_names(self) -> &'h [String] {
        &self.0.alias_names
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
    pub(super) fn all_defs(self, _: Overview<'_>) -> &'h [Def] {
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
        (self.0.entries.get(&d)).map(|e| *e == velt_sema::hir::Entry::Sites)
    }

    /// Is definition `d` a prebuilt hook the program calls in its object (`hir::Entry::Hook`)?
    pub(super) fn is_hook_entry(self, d: DefId) -> bool {
        self.0.entries.get(&d) == Some(&velt_sema::hir::Entry::Hook)
    }

    /// Every implementation, by index.
    pub(super) fn all_impls(self, _: Overview<'_>) -> &'h [ImplDef] {
        &self.0.impls
    }
}

impl<'h> DefSet<'h> {
    #[inline]
    pub(super) fn contains(self, d: &DefId) -> bool {
        record::asked("def", || d.say(), || Said::Content(*d));
        self.1.contains(d)
    }

    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }

    pub(super) fn all(self, _: Overview<'_>) -> std::collections::hash_set::Iter<'h, DefId> {
        self.1.iter()
    }
}

impl<'h, V> DefTable<'h, V> {
    #[inline]
    pub(super) fn get(self, d: &DefId) -> Option<&'h V> {
        record::asked("def", || d.say(), || Said::Content(*d));
        self.0.get(d)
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

    pub(super) fn all(self, _: Overview<'_>) -> std::collections::hash_set::Iter<'h, T> {
        self.1.iter()
    }
}

impl<'h, K: Eq + Hash, V> TableOf<'h, K, V> {
    #[inline]
    pub(super) fn get<Q: Eq + Hash + Say + ?Sized>(self, k: &Q) -> Option<&'h V>
    where
        K: std::borrow::Borrow<Q>,
        V: Say,
    {
        let v = self.1.get(k);
        record::asked(self.0, || k.say(), || said_of(v));
        v
    }

    pub(super) fn is_empty(self) -> bool {
        let yes = self.1.is_empty();
        record::asked(self.0, || ().say(), || yes.say());
        yes
    }

    pub(super) fn all(self, _: Overview<'_>) -> std::collections::hash_map::Iter<'h, K, V> {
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

    pub(super) fn all(self, _: Overview<'_>) -> &'h [T] {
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

impl<'h> Views<'h> {
    pub(super) fn pairs(self) -> ListOf<'h, (TyId, TyId)> {
        ListOf("view_pairs", &self.0.pairs)
    }

    pub(super) fn casts(self) -> ListOf<'h, Span> {
        ListOf("view_casts", &self.0.casts)
    }

    pub(super) fn getters(self) -> ListOf<'h, DefId> {
        ListOf("view_getters", &self.0.getters)
    }

    pub(super) fn uncopied(self) -> ListOf<'h, TyId> {
        ListOf("view_uncopied", &self.0.uncopied)
    }

    pub(super) fn extended(self) -> ListOf<'h, DefId> {
        ListOf("view_extended", &self.0.extended)
    }

    pub(super) fn tested(self) -> ListOf<'h, (TyId, TyId, String)> {
        ListOf("view_tested", &self.0.tested)
    }

    pub(super) fn strings(self) -> ListOf<'h, Span> {
        ListOf("view_strings", &self.0.strings)
    }

    pub(super) fn anywhere(self) -> bool {
        let yes = self.0.anywhere;
        record::asked("views_anywhere", || ().say(), || yes.say());
        yes
    }

    fn ask(self, what: &str, of: &Said) -> Option<Said> {
        match what {
            "view_pairs" => self.pairs().ask(of),
            "view_casts" => self.casts().ask(of),
            "view_getters" => self.getters().ask(of),
            "view_uncopied" => self.uncopied().ask(of),
            "view_extended" => self.extended().ask(of),
            "view_strings" => self.strings().ask(of),
            // (What it has is an answer of its own: any_set_tested.rs.)
            "view_tested" => <()>::unsay(of).map(|()| self.0.tested.is_empty().say()),
            "views_anywhere" => <()>::unsay(of).map(|()| self.0.anywhere.say()),
            _ => None,
        }
    }
}

impl<'h> Hooks<'h> {
    /// The set itself, for what no function asks (boxing/seed.rs).
    pub(in crate::lower) fn set(self) -> &'h HookSet {
        self.0
    }

    #[inline]
    pub(super) fn contains(self, index: usize) -> bool {
        let yes = self.0.contains(index);
        record::asked("hooks_demanded", || index.say(), || yes.say());
        yes
    }
}

// Asked again (again.rs).
impl<T: Eq + Hash + Unsay> SetOf<'_, T> {
    fn ask(self, of: &Said) -> Option<Said> {
        ask_set(of, self.1.is_empty(), |t| self.1.contains(t))
    }
}

impl<K: Eq + Hash + Unsay, V: Say> TableOf<'_, K, V> {
    fn ask(self, of: &Said) -> Option<Said> {
        match K::unsay(of).and_then(|k| self.1.get(&k)) {
            Some(v) => Some(said_of(Some(v))),
            None => ask_set(of, self.1.is_empty(), |t| self.1.contains_key(t)),
        }
    }
}

/// What a table has.
fn said_of<V: Say>(v: Option<&V>) -> Said {
    match v {
        Some(v) => (true, v).say(),
        None => false.say(),
    }
}

impl<V> ImplTable<'_, V> {
    fn ask(self, of: &Said) -> Option<Said> {
        match of {
            Said::Imp(i) => Some(self.1.contains_key(i).say()),
            _ => <()>::unsay(of).map(|()| self.1.is_empty().say()),
        }
    }
}

impl<T: PartialEq + Unsay> ListOf<'_, T> {
    fn ask(self, of: &Said) -> Option<Said> {
        ask_set(of, self.1.is_empty(), |t| self.1.contains(t))
    }
}
