//! The counted types carried from one lowering of a program to the next (`velt dev`,
//! docs/internals/design/dev-warm-front-end.md step 2).
//!
//! `lower_program` lowers the whole program again while a pass finds more types that must be
//! counted: about half of a dev reload's lowering is the pass that only finds them. The edit a
//! reload lowers rarely changes them, so the dev host hands the previous version's counted
//! types back as a seed, and the first pass already uses them: when it finds nothing more, it is
//! the only pass.
//!
//! The seed names types by their stable spelling (`Cx::type_key`, the one symbols use) and
//! definitions by their qualified names: the type table of the next version is another one. A
//! name the next program does not have is dropped. Counted sets only grow within a lowering
//! (`Cx::close_boxing`), so a seed never takes a type out; one the program no longer needs stays
//! counted until the host restarts. For the sets carried that is a representation the edited
//! program cannot observe: more counting, an `any` table slot it does not use, an identity for
//! closures it no longer compares. Not for what decides whether an `RwLock`'s `read` is exclusive:
//! a read that stayed exclusive after the edit removed the reason would not let two readers in at
//! once, so readers waiting for each other could deadlock where the cold build lets them both
//! read. So `lock_exclusive` is never seeded, and a lowering that the seed may have given one is done
//! again (below).
//!
//! `lock_reach` makes it of the weak sets (`weak_roots`, `weak`, and `weak_object` with its
//! `dyn_types`) and the proxy sets. The weak sets are carried: a class that only an earlier version
//! held weakly stays weak-capable, as its live objects are, and one the next version newly holds so
//! is a reason to restart. The proxy sets are carried ([`ProxySeed`]): each pass finds the
//! types the conversions made for the ones of the pass before may hold, so a program that proxies
//! its state took two or three passes to find them all again, at every reload. They are left out
//! where the next version calls fewer of std's hooks than this one, as the code of a possible
//! proxy calls them, and a version that makes no proxy any more is lowered without the seed
//! (`Cx::seed_outlived`): whether a program makes proxies decides more than representation
//! (what a conversion out of `any` copies).
//!
//! Those sets are built by walking counted types (`close_weak` follows a weak key's fields into
//! counted classes), seeded ones included, so a class counted only because the seed names it can
//! still become weak-capable and make a read of it exclusive. So a seeded lowering that ends with
//! a lock that only such a fact makes exclusive is done again without the seed
//! (`Cx::excludes_by_facts`): such programs are rare, and they only lose the passes the seed
//! would have saved.
//!
//! A debug build starts from its last one's counted types too (`crate::lower_started`). It keeps what
//! an earlier version counted as well, so it bounds that: `veltc`'s `driver/last_counted.rs`.
//!
//! Type keys name a class or interface by its qualified name, and every object literal that
//! implements interface `I` by one hidden struct name (`hidden_struct_def`), so several types may
//! have one key: a seed's name counts all of them, those that belong in the set it is in
//! (set_kinds.rs). An edit can also make a name another kind of type. The recursive object types are
//! not taken from a seed: every lowering starts from them.
//!
//! The seed is also what the dev host compares to tell whether the running program's values fit
//! the next version's code ([`CountedSeed::representation_change`], #2653): a class the running
//! version did not count holds no count in front of its objects, which code that counts it would
//! read and free by. A seed never takes a type out, but it adds what the next version newly
//! counts, and a lowering done again without it may count fewer.

mod bytes;
mod change;
mod lists;

use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use velt_common::std_hooks::HookSet;
use velt_sema::hir::{DefId, Nothing, TyId, TyKind};

mod begins;
mod known;
mod made;
mod names;
mod proxies;
mod starter;
mod std_uses;
mod tables;
mod text;
mod traced;
mod wanted;

use self::traced::with_weak;
use super::set_kinds::{Holds, HoldsDefs};
use super::shapes::Shapes;
use super::Boxing;
use crate::lower::ask::Known;
use crate::lower::record;
use crate::lower::Cx;
pub(in crate::lower) use names::Names;
use starter::modules_of;
pub(in crate::lower) use std_uses::Started;
use tables::TableName;

/// The counted types of a lowered program, in a form that outlives its type table. Copies share
/// them: a version of `velt dev` that a reload lowered into the one before has the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountedSeed(Arc<Counted>);

impl std::ops::Deref for CountedSeed {
    type Target = Counted;

    fn deref(&self) -> &Counted {
        &self.0
    }
}

/// A seed that others share is copied by the first change to it.
impl std::ops::DerefMut for CountedSeed {
    fn deref_mut(&mut self) -> &mut Counted {
        Arc::make_mut(&mut self.0)
    }
}

/// What a [`CountedSeed`] holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    /// [`Boxing`]'s sets of types, in the order of [`Cx::seed`]'s destructuring.
    types: Vec<BTreeSet<String>>,
    /// How to make the types in `types` that lowering made, instances of generic code (std's
    /// `Held<T>` of a value it retires), which the next version's type table lacks: the spelling of
    /// each, what it is and the spellings of its parts. In the order lowering made them, which
    /// the order of code follows where types are listed by their numbers (made.rs).
    made: Vec<(String, Made, Vec<String>)>,
    /// [`Boxing`]'s sets of definitions, likewise.
    defs: Vec<BTreeSet<String>>,
    /// [`Boxing`]'s flags, likewise.
    flags: Vec<bool>,
    /// A cycle collection looks into dynamic values, and the `any` tables say how
    /// (`CycleCapable::any_walked`).
    any_walked: bool,
    /// The class hierarchies of `CycleCapable::in_cells`, all and those of its `only`. Not compared: no
    /// live value carries them.
    in_cells: [BTreeSet<String>; 2],
    /// A cycle collection may run code of the program (`CycleCapable::runs_code`).
    collections_run_code: bool,
    any_call_keys: BTreeSet<String>,
    any_write_keys: BTreeSet<String>,
    /// The names std's code was asked for by in this version of a running program or one before it
    /// ([`CountedSeed::std_uses`]). Not compared.
    std_uses: BTreeSet<String>,
    /// The proxy sets, of a program that makes proxies and has no lock value (module docs).
    proxies: Option<ProxySeed>,
    /// The program was lowered without the `await` steps, which nothing in it observes
    /// (await_order.rs): the next version starts so, and is lowered again with them where
    /// something of it does (`lower_program_kept`).
    pub(crate) no_await_steps: bool,
    /// What the trace glue looks into: the closures function values may hold, of a program with the
    /// cycle collector or weak maps, and for a build the rest of what weak maps need. Not compared: an
    /// environment that isn't found is left out.
    traced: Option<traced::TracedSeed>,
    /// The start of a build or of `velt dev`, by the names [`Cx::numbered_names`] gives, not a running
    /// version's.
    pub(in crate::lower) for_build: bool,
    /// What the lowering asked for (`Cx::asks`).
    pub(in crate::lower) asks: Vec<bool>,
    /// It is of a version of a running program that no longer asks for something an earlier one did
    /// (`boxing::outgrown`): the program's next start is from nothing.
    pub(in crate::lower) outgrown: bool,
    /// The lowering it is of started from a seed.
    pub(in crate::lower) started: Started,
    /// It is what other programs share (starter.rs), not what an earlier build of this one counted.
    pub(in crate::lower) borrowed: bool,
    /// The modules of packages the program loaded, of a build (starter.rs).
    modules: BTreeSet<String>,
    /// The implementation tables that the trace glue dispatches on. Not compared: no live value carries
    /// them.
    iface_tables: BTreeSet<TableName>,
    /// More sets that are compared ([`CountedSeed::representation_change`]): live values
    /// carry them too (a weak-capable object's flag, a tagged proxy pointer). Weak-capable
    /// types and class hierarchies, then the types and hierarchies that may hold a proxy.
    unseeded_types: Vec<BTreeSet<String>>,
    unseeded_defs: Vec<BTreeSet<String>>,
    /// `weak_object`.
    unseeded_flags: Vec<bool>,
    /// The types and classes whose objects keep the keys they lack in one more field
    /// (extra_keys.rs), which another version's objects may not have (#7208). Compared only.
    keeping: BTreeSet<String>,
    /// Every type key and definition name the program has, counted or not: a name whose
    /// counting differs between two versions matters only when both have it (a new class has no
    /// live objects yet).
    pub(crate) known: known::Known,
    /// The names of the module state's slots a version of `velt dev` had, where it left some out
    /// (module_state/unread.rs): the next version has them too. Not compared.
    pub(in crate::lower) slots: BTreeSet<String>,
    /// The types that objects with extra keys are made of, in a version of `velt dev`, in order, and those that
    /// have a number in a pointer to one (extra_order.rs). The second is compared.
    pub(in crate::lower) sources: Vec<String>,
    pub(in crate::lower) tagged: Vec<String>,
    /// The type arguments of calls of generic function values, in `velt dev` (lists.rs). Not compared:
    /// the tables they are in are.
    lists: Vec<lists::SlotLists>,
    /// The program's types and signatures, compared only.
    shapes: Shapes,
}

/// What a type of [`CountedSeed::made`] is, of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Made {
    /// The class or enum of this name at its type arguments, or the object type or union that is
    /// written so (`Cx::shape_name`).
    Class(String),
    /// The interface of this name at its type arguments.
    Iface(String),
    Array,
    Option(Nothing),
    Tuple,
    Map,
    Promise,
    Result,
    Shared,
    Ptr,
    /// Its parameters, what it returns and what it throws; whether the last parameter is a rest
    /// one.
    Fn(bool),
    /// A type without parts, as the keys of closures have it (cycles_keys.rs).
    Plain(TyKind),
}

/// The types and class hierarchies that may hold a proxy, and what finding them again would
/// start from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ProxySeed {
    /// The program makes proxies (`Boxing::proxies_anywhere`).
    anywhere: bool,
    roots: BTreeSet<String>,
    types: BTreeSet<String>,
    /// The names of the fields of `types`' (`Standing::shapes`).
    shapes: BTreeSet<Vec<String>>,
    traced: BTreeSet<String>,
    /// The hooks of std the program called for.
    hooks: HookSet,
}

/// What each of [`CountedSeed::types`] decides about values of its types, for
/// [`CountedSeed::representation_change`]; `None`: nothing live values carry (`interior` only
/// changes which parameters are `noalias`, decided per version).
const TYPE_SETS: [Option<&str>; 8] = [
    Some("counted"),
    None,
    Some("held by identity as an interface"),
    Some("copied by a transfer"),
    Some("an array view"),
    Some("an `RwLock` value"),
    Some("counted under an `RwLock`"),
    Some("an overload set with its function"),
];

/// Which of [`CountedSeed::types`] are the arrays that may be views.
const ARRAY_VIEWS: usize = 4;
/// And of the tuples that may be views.
const TUPLE_VIEWS: usize = 10;

/// And the records.
const RECORD_VIEWS: usize = 8;

/// Which of [`CountedSeed::defs`] are the cycle-capable class hierarchies.
const CYCLE_CAPABLE: usize = 4;

/// Likewise for [`CountedSeed::defs`].
const DEF_SETS: [&str; 6] = [
    "counted",
    "counted (recursive)",
    "carrying its `any` table",
    "counted under an `RwLock`",
    "cycle-capable (released through the cycle collector)",
    // What its fields hold may be replaced through one: code that lends them without a count, in a
    // function of the old version that waits, would use what the new one's write frees.
    "held as an `any`, in a program that writes through one",
];

/// Likewise for [`CountedSeed::unseeded_types`] and [`CountedSeed::unseeded_defs`] (the last has
/// class hierarchies only).
const UNSEEDED_SETS: [&str; 3] = [
    "weak-capable",
    "a possible proxy",
    "reached from a weak map",
];

/// How many [`CountedSeed::flags`] there are: [`FLAGS`] names each, and `with_seed` sets each.
const FLAG_COUNT: usize = 24;

/// What each of [`CountedSeed::flags`] decides, program-wide, about live values or the tables
/// they point at.
const FLAGS: [&str; FLAG_COUNT] = [
    "how `any` values hold objects",
    "the identity of function values",
    "the `any` tables of generic closures",
    "the `any` tables' write slots",
    "the properties of function values",
    "the `any` tables' `in` slot",
    "the transfer entries of environments",
    "the `any` tables' delete slot",
    "the `any` tables' keys slot",
    "the `any` tables' reflection slot",
    "whether a read of a record held as `any` asks again",
    "the `any` tables' number slot",
    "what a shared read counts",
    "the `any` tables' member slots",
    "the wrappers of function values",
    "whether a function's apply slot calls one that returns a promise",
    "how `any` values compare promises of two types",
    "the `any` tables' try-write slot",
    "whether an array's drop tests for an owner of its buffer",
    "the environments of rest wrappers",
    "the scoped many-threads walk of values that can hold cycles",
    "functions whose call can't be made held as `any`",
    "what a function made from an `any` with properties is as an `any`",
    "whether a `with` takes the module lock for the record view of a function",
];

impl CountedSeed {
    /// The names of definitions it has.
    fn def_names(&self) -> impl Iterator<Item = &String> {
        let made = self.made.iter().filter_map(|(_, what, _)| match what {
            Made::Class(n) | Made::Iface(n) => Some(n),
            _ => None,
        });
        let sets = self.defs.iter().chain(&self.unseeded_defs).flatten();
        sets.chain(self.proxies.iter().flat_map(|p| &p.roots))
            .chain(self.iface_tables.iter().map(|t| &t.iface))
            .chain(self.lists.iter().map(|(d, ..)| d))
            .chain(self.traced.iter().flat_map(|t| t.generic_ifaces()))
            .chain(made)
    }

    /// Whether one of its sets names `name` (a type key, or `adt Node` for a definition).
    #[cfg(test)]
    pub(crate) fn names(&self, name: &str) -> bool {
        (self.types.iter().chain(&self.defs)).any(|s| s.contains(name))
    }

    /// Is the class hierarchy `name` cycle-capable?
    #[cfg(test)]
    pub(crate) fn cycle_capable(&self, name: &str) -> bool {
        self.defs[CYCLE_CAPABLE].contains(name)
    }

    /// Whether building the trace glue made some of what it looks through (late_answers/traces.rs).
    pub(in crate::lower) fn glue_makes_traced(&self) -> bool {
        self.traced.as_ref().is_some_and(|t| t.by_glue)
    }

    pub(in crate::lower) fn note_glue(&mut self, makes: bool) {
        if let Some(traced) = &mut self.traced {
            traced.by_glue = makes;
        }
    }

    /// A seed that counts these classes, for the tests of who keeps one.
    pub fn for_test(classes: impl Iterator<Item = String>, started: bool) -> CountedSeed {
        CountedSeed(Arc::new(Counted {
            defs: vec![classes.collect()],
            flags: vec![false; FLAG_COUNT],
            started: Started(started),
            ..Counted::default()
        }))
    }

    /// How many types and definitions it counts.
    pub fn count(&self) -> usize {
        self.types.iter().chain(&self.defs).map(BTreeSet::len).sum()
    }

    /// Tells nothing (the first version's, or a program that counts nothing): nothing to add. What the
    /// check says of a program by itself is none of it.
    pub fn is_empty(&self) -> bool {
        let said = |k: &String| k.strip_prefix('\u{1}') == Some(crate::lower::thrown_value::WRAPS);
        self.types.iter().all(BTreeSet::is_empty)
            && self.defs.iter().all(BTreeSet::is_empty)
            && !self.flags.contains(&true)
            && self.any_call_keys.iter().all(said)
            && self.any_write_keys.is_empty()
            && self.proxies.is_none()
            && !self.no_await_steps
    }
}

/// `opts` without a seed: the cold lowering a seeded one falls back to.
pub(in crate::lower) fn without_seed<'a>(
    opts: &crate::LowerOptions<'a>,
) -> crate::LowerOptions<'a> {
    crate::LowerOptions {
        counted_seed: None,
        ..*opts
    }
}

impl Cx<'_> {
    /// `b` as a seed for the next version of the program.
    pub(in crate::lower) fn seed(&mut self, b: &Boxing) -> CountedSeed {
        let mut seed = self.names_in(b, &Names::default());
        let all = &mut *seed;
        all.keeping = self.keeping_types();
        all.known = self.known_names();
        all.shapes = self.shapes();
        all.slots = self.needed_slots();
        [all.sources, all.tagged] = self.extra_names();
        seed
    }

    /// `b` as the start of the program's next build (`crate::lower_started`): the seed without
    /// what only tells two versions apart.
    pub(in crate::lower) fn start(&mut self, b: &Boxing) -> CountedSeed {
        let names = self.numbered_names().clone();
        let mut seed = self.names_in(b, &names);
        seed.modules = modules_of(self.hir.all_defs(record::between()));
        seed
    }

    /// The names of what `b` holds.
    fn names_in(&mut self, b: &Boxing, names: &Names) -> CountedSeed {
        let tables = b.iface_traced.whole(record::between());
        let iface_tables = self.tables_named(tables, names);
        // Every field, so that a new one cannot be forgotten here.
        let Boxing {
            roots,
            boxes,
            interior,
            identity_dyns,
            // Not seeded: found again by each lowering (it enters a context in `run`), so a program
            // that uses contexts costs a reload one more pass.
            contexts: _,
            set_fns,
            any_call_keys,
            any_write_keys,
            recursive,
            transferred,
            // Whether a class or type is weak-capable decides whether an `RwLock` read of it is
            // exclusive (locks.rs `lock_reach`), which is behavior (module docs): a lowering that it
            // may have come from is done again without the seed (`Cx::seed_outlived`).
            weak_roots,
            weak_graph_roots,
            weak,
            weak_object,
            weak_graph,
            // Seeded by its class hierarchies, which the allocation, release and free of a tracked
            // class read (`Cx::tracked_class`): the rest no code reads (`ClosedCycles`). None
            // where the build didn't compute the set.
            cycles,
            env_traced,
            // Not seeded: found again by each lowering, like the weak sets.
            weak_envs: _,
            // Said by `env_traced` (`with_seed`).
            closures_traced: _,
            built_classes,
            iface_traced,
            class_instances: _,
            gen_types: _,
            dyn_types: _,
            any_held,
            direct_fns,
            dyn_to_any,
            proxy_roots,
            proxy_types,
            proxies_anywhere,
            // Found by its name (`with_seed`).
            proxy_class: _,
            proxy_traced,
            array_views,
            record_views,
            record_shaped,
            tuple_views,
            frozen_arrays,
            // Not seeded: what a call asks, no representation.
            never_fns: _,
            lock_values,
            lock_roots,
            lock_boxes,
            // Not seeded: an exclusive `read` is behavior, not representation (module docs).
            lock_exclusive: _,
            // Not seeded: found from what the reads of this version run.
            lock_builds: _,
            gens_ask: _,
            // Read by name (`flags`).
            any_identity: _,
            fn_identity: _,
            generic_any: _,
            any_writes: _,
            fn_props: _,
            any_has: _,
            shared_fns: _,
            any_delete: _,
            any_keys: _,
            any_reflect: _,
            any_named_reads: _,
            any_number: _,
            read_indirect: _,
            any_members: _,
            fn_wrappers: _,
            any_applies: _,
            any_promise_types: _,
            any_try_writes: _,
            array_owners: _,
            rest_wrappers: _,
            cycle_walks: _,
            any_never_calls: _,
            callable_anys: _,
            fn_views: _,
        } = b;
        let o = record::between();
        let types = |s: &mut dyn Iterator<Item = &TyId>| {
            s.map(|t| self.seed_type_name(*t, names)).collect()
        };
        let defs = |s: &mut dyn Iterator<Item = &DefId>| {
            s.filter_map(|d| self.seed_def_name(*d, names)).collect()
        };
        // Views may be proxies in a program that makes none itself.
        let anywhere = proxies_anywhere.get();
        let proxies = anywhere
            || !(proxy_roots.is_empty() && proxy_types.is_empty() && proxy_traced.is_empty());
        let held = [
            boxes,
            interior,
            identity_dyns,
            transferred,
            array_views,
            direct_fns,
            proxy_types,
            weak,
        ];
        let held = held.into_iter().flat_map(|s| s.all(o));
        let traced = built_classes.whole(o).iter();
        let traced = traced.chain(iface_traced.whole(o).values().flatten().map(|(_, t)| t));
        let made = held.chain(proxy_traced.all(o)).chain(traced).copied();
        let made = made.chain(traced::env_types(env_traced.whole(o)));
        let made = made.chain(self.list_types());
        let made = self.made_types(made, names);
        let looks = weak_graph.get() || !env_traced.whole(o).is_empty();
        CountedSeed(Arc::new(Counted {
            made,
            types: vec![
                types(&mut boxes.all(o)),
                types(&mut interior.all(o)),
                types(&mut identity_dyns.all(o)),
                types(&mut transferred.all(o)),
                types(&mut array_views.all(o)),
                types(&mut lock_values.all(o)),
                types(&mut lock_boxes.all(o)),
                types(&mut set_fns.all(o)),
                types(&mut record_views.all(o)),
                types(&mut frozen_arrays.all(o)),
                types(&mut tuple_views.all(o)),
                types(&mut record_shaped.all(o)),
                types(&mut direct_fns.all(o)),
                types(&mut built_classes.whole(o).iter()),
            ],
            iface_tables,
            defs: vec![
                defs(&mut roots.all(o)),
                defs(&mut recursive.all(o)),
                defs(&mut dyn_to_any.all(o)),
                defs(&mut lock_roots.all(o)),
                defs(&mut cycles.0.iter().flat_map(|c| c.walked.iter())),
                defs(&mut any_held.all(o)),
            ],
            flags: flags(b).to_vec(),
            any_walked: cycles.0.as_ref().is_some_and(|c| c.any_walked),
            in_cells: [
                defs(&mut cycles.0.iter().flat_map(|c| c.in_cells.any.iter())),
                defs(&mut cycles.0.iter().flat_map(|c| c.in_cells.only.iter())),
            ],
            collections_run_code: cycles.0.as_ref().is_some_and(|c| c.runs_code),
            any_call_keys: any_call_keys.all(o).cloned().collect(),
            any_write_keys: any_write_keys.all(o).cloned().collect(),
            proxies: proxies.then(|| ProxySeed {
                anywhere,
                roots: defs(&mut proxy_roots.all(o)),
                types: types(&mut proxy_types.all(o)),
                shapes: self.field_names_of(proxy_types.all(o)),
                traced: types(&mut proxy_traced.all(o)),
                hooks: self.hir.hooks_demanded().set().clone(),
            }),
            no_await_steps: self.no_await_steps,
            traced: looks.then(|| self.traced_seed(b, names)),
            unseeded_types: vec![types(&mut weak.all(o)), types(&mut proxy_types.all(o))],
            unseeded_defs: vec![
                defs(&mut weak_roots.all(o)),
                defs(&mut proxy_roots.all(o)),
                defs(&mut weak_graph_roots.all(o)),
            ],
            unseeded_flags: vec![weak_object.get()],
            lists: self.lists_named(names),
            ..Counted::default()
        }))
    }

    /// Is `d` no code's of this version: what stands there for its number alone (`hir::LeftOver`), or what a warm
    /// check leaves of a closure that is gone? A build of the same sources has none.
    pub(in crate::lower) fn is_left_over(&self, d: DefId) -> bool {
        let gone = |d: DefId| match self.hir.def(d) {
            velt_sema::hir::Def::Fn(f) => velt_sema::interface::is_gone_closure(&f.name),
            _ => false,
        };
        self.types.left.has_def(d) || gone(d)
    }

    /// Not a class of std's that no value is of, there for the tables that name it alone, nor a function of std's
    /// that no live code calls, whose body was never checked: what is said of them holds of no value and no call.
    pub(super) fn is_used(&self, d: DefId) -> bool {
        match self.hir.def(d) {
            velt_sema::hir::Def::Adt(a) => !a.absent,
            velt_sema::hir::Def::Fn(_) => !self.hir.unchecked().contains(&d),
            _ => true,
        }
    }

    /// Every type key and definition name of the program ([`CountedSeed::known`]). Types made
    /// in an earlier pass around one of its shape placeholders are left out: no value has them. So are those
    /// left over from the version before (`hir::LeftOver`): what that one counted of them is kept by itself
    /// (`CountedSeed::representation_change`), for the day they return.
    fn known_names(&self) -> known::Known {
        let (stale, o) = (self.stale_ph_types(), record::between());
        let types = (0..self.types.len())
            .filter(|&i| !stale.get(i).copied().unwrap_or(true))
            .filter(|&i| !self.types.left.has_type(TyId(i as u32)))
            .map(|i| self.type_key(TyId(i as u32)));
        let defs = (0..self.hir.all_defs(o).len())
            .map(|i| DefId(i as u32))
            .filter(|&d| !self.is_left_over(d));
        let defs = defs.filter(|&d| self.is_used(d));
        known::Known::of(types.chain(defs.filter_map(|d| self.plain_def_name(d))))
    }

    /// `b` with what `seed` names that this program has added: the counted types the first
    /// pass starts from.
    pub(in crate::lower) fn with_seed(&mut self, mut b: Boxing, seed: &CountedSeed) -> Boxing {
        if seed.is_empty() {
            return b;
        }
        let names = match seed.for_build {
            true => self.numbered_names().clone(),
            false => Names::default(),
        };
        let mut defs: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        let mentioned = self.mentioned(seed.def_names());
        for d in (0..self.hir.all_defs(record::between()).len()).map(|i| DefId(i as u32)) {
            if !mentioned.has(d) || self.types.left.has_def(d) {
                continue;
            }
            if let Some(name) = self.seed_def_name(d, &names) {
                defs.entry(name).or_default().push(d);
            }
        }
        let tys = self.seed_types(seed, &defs, &names);
        let iface_tables = self.tables_of_seed(&seed.iface_tables, &tys, &defs, &names);
        self.lists_of(seed, &defs, &tys);
        let named = |names: Option<&BTreeSet<String>>, what: Holds| -> Vec<TyId> {
            (names.into_iter().flatten())
                .filter_map(|n| tys.get(n))
                .flatten()
                .copied()
                .filter(|&t| self.belongs(t, what))
                .collect()
        };
        let t = |i: usize, what: Holds| named(seed.types.get(i), what);
        b.boxes.extend(t(0, Holds::Boxed));
        b.interior.extend(t(1, Holds::Any));
        b.identity_dyns.extend(t(2, Holds::Iface));
        b.transferred.extend(t(3, Holds::Counted));
        b.array_views.extend(t(ARRAY_VIEWS, Holds::Array));
        b.lock_values.extend(t(5, Holds::Any));
        b.lock_boxes.extend(t(6, Holds::Boxed));
        b.set_fns.extend(t(7, Holds::Object));
        b.record_views.extend(t(RECORD_VIEWS, Holds::Record));
        b.frozen_arrays.extend(t(9, Holds::Array));
        b.tuple_views.extend(t(TUPLE_VIEWS, Holds::Tuple));
        b.record_shaped.extend(t(11, Holds::Record));
        b.direct_fns.extend(t(12, Holds::Function));
        let named_defs = |names: Option<&BTreeSet<String>>, what: HoldsDefs| -> Vec<DefId> {
            (names.into_iter().flatten())
                .filter_map(|n| defs.get(n))
                .flatten()
                .copied()
                .filter(|&d| self.def_belongs(d, what))
                .collect()
        };
        // Found again whole by every pass that needs them (weak.rs `close_weak`).
        let weak = (seed.traced.as_ref()).filter(|t| t.weak);
        // A pass finds out only at its end whether it made a closure to watch (weak.rs): one of these.
        let watches = !self.hir.closure_changes().is_empty();
        if self.collects_cycles() || weak.is_some() || watches {
            let mut built = t(13, Holds::Class);
            built.sort_by_key(|t| t.0);
            b.built_classes.set(built);
            b.iface_traced.set(iface_tables);
            if let Some(traced) = &seed.traced {
                let envs = self.envs_of_seed(&traced.envs, &tys, &defs);
                b.closures_traced.set(!envs.is_empty());
                b.weak_envs.set(traced.weak && !envs.is_empty());
                b.env_traced.set(envs);
            }
        }
        // Not the recursive object types (1): `Boxing::initial` finds them.
        let d = |i: usize, what: HoldsDefs| named_defs(seed.defs.get(i), what);
        b.roots.extend(d(0, HoldsDefs::Roots));
        b.dyn_to_any.extend(d(2, HoldsDefs::Ifaces));
        b.lock_roots.extend(d(3, HoldsDefs::Roots));
        b.any_held.extend(d(5, HoldsDefs::Roots));
        let cycle_roots = d(CYCLE_CAPABLE, HoldsDefs::Roots);
        if seed.any_walked || seed.collections_run_code || !cycle_roots.is_empty() {
            let cycles = b.cycles.0.get_or_insert_with(Default::default);
            cycles.walked.extend(cycle_roots.iter().copied());
            cycles.any_walked |= seed.any_walked;
            let [any, only] = &seed.in_cells;
            let held = &mut cycles.in_cells;
            (held.any).extend(named_defs(Some(any), HoldsDefs::Roots));
            (held.only).extend(named_defs(Some(only), HoldsDefs::Roots));
            // Every pass finds the set anew (`Cx::cycle_analysis`), and keeps these.
            cycles.seeded = (cycle_roots.into_iter().collect(), seed.any_walked);
            cycles.runs_code |= seed.collections_run_code;
        }
        let flags: [&mut Known<bool>; FLAG_COUNT] = [
            &mut b.any_identity,
            &mut b.fn_identity,
            &mut b.generic_any,
            &mut b.any_writes,
            &mut b.fn_props,
            &mut b.any_has,
            &mut b.shared_fns,
            &mut b.any_delete,
            &mut b.any_keys,
            &mut b.any_reflect,
            &mut b.any_named_reads,
            &mut b.any_number,
            &mut b.read_indirect,
            &mut b.any_members,
            &mut b.fn_wrappers,
            &mut b.any_applies,
            &mut b.any_promise_types,
            &mut b.any_try_writes,
            &mut b.array_owners,
            &mut b.rest_wrappers,
            &mut b.cycle_walks,
            &mut b.any_never_calls,
            &mut b.callable_anys,
            &mut b.fn_views,
        ];
        for (flag, &seeded) in flags.into_iter().zip(&seed.flags) {
            *flag |= seeded;
        }
        b.any_call_keys.extend(seed.any_call_keys.iter().cloned());
        b.any_write_keys.extend(seed.any_write_keys.iter().cloned());
        b.weak
            .extend(named(seed.unseeded_types.first(), Holds::Counted));
        let roots = |i: usize| named_defs(seed.unseeded_defs.get(i), HoldsDefs::Roots);
        b.weak_roots.extend(roots(0));
        b.weak_graph_roots.extend(roots(2));
        b.weak_object |= seed.unseeded_flags.contains(&true);
        if let Some(traced) = weak {
            b.weak_graph.set(true);
            with_weak(&mut b, traced, &tys);
        }
        if let Some((p, class)) = self.seeded_proxies(seed) {
            b.proxies_anywhere.set(p.anywhere);
            b.proxy_class.set(Some(class));
            (b.proxy_roots).extend(named_defs(Some(&p.roots), HoldsDefs::Roots));
            (b.proxy_types).extend(named(Some(&p.types), Holds::Proxiable));
            (b.proxy_traced).extend(named(Some(&p.traced), Holds::Any));
        }
        // A lock that the shape of its value makes exclusive is so before any pass says it.
        let locks: Vec<TyId> = b.lock_values.all(record::between()).copied().collect();
        for v in locks {
            if !self.lock_reach_by(None, v, &mut vec![]) {
                b.lock_exclusive.insert(v);
            }
        }
        b
    }

    /// Whether the lowering of this pass, started from a seed, has to be done again without it: a
    /// lock's `read` may follow the seed ([`Cx::excludes_by_facts`]), or the seed's
    /// program made proxies and this one makes none (module docs).
    pub(in crate::lower) fn seed_outlived(&mut self, next: &Boxing) -> bool {
        self.excludes_by_facts(next)
            || (next.proxies_anywhere.get() && !self.makes_proxies_anywhere())
    }
}

/// The program-wide choices of `b`, as [`FLAGS`] names them.
pub(super) fn flags(b: &Boxing) -> [bool; FLAG_COUNT] {
    [
        b.any_identity.get(),
        b.fn_identity.get(),
        b.generic_any.get(),
        b.any_writes.get(),
        b.fn_props.get(),
        b.any_has.get(),
        b.shared_fns.get(),
        b.any_delete.get(),
        b.any_keys.get(),
        b.any_reflect.get(),
        b.any_named_reads.get(),
        b.any_number.get(),
        b.read_indirect.get(),
        b.any_members.get(),
        b.fn_wrappers.get(),
        b.any_applies.get(),
        b.any_promise_types.get(),
        b.any_try_writes.get(),
        b.array_owners.get(),
        b.rest_wrappers.get(),
        b.cycle_walks.get(),
        b.any_never_calls.get(),
        b.callable_anys.get(),
        b.fn_views.get(),
    ]
}
