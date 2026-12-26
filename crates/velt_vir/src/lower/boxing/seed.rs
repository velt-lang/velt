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
//! read. So `lock_exclusive` is never seeded, nor what `lock_reach` makes it of: the weak sets
//! (`weak_roots`, `weak`, and `weak_object` with its `dyn_types`), which each lowering finds
//! again, and in a program with a lock value the proxy sets.
//!
//! In a program without one the proxy sets are carried ([`ProxySeed`]): each pass finds the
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
//! a lock value and any weak or proxy fact is done again without the seed
//! (`Boxing::locks_may_follow_seed`, `lower_program_seeded`): such programs are rare, and they
//! only lose the passes the seed would have saved.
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

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::HookSet;
use velt_sema::hir::{DefId, Nothing, TyId, TyKind};

use super::set_kinds::{Holds, HoldsDefs};
use super::shapes::Shapes;
use super::Boxing;
use crate::lower::ask::Known;
use crate::lower::record;
use crate::lower::Cx;

/// The counted types of a lowered program, in a form that outlives its type table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountedSeed {
    /// [`Boxing`]'s sets of types, in the order of [`Cx::seed`]'s destructuring.
    types: Vec<BTreeSet<String>>,
    /// How to make the types in `types` that lowering made, instances of generic code (std's
    /// `Held<T>` of a value it retires), which the next version's type table lacks: by the
    /// spelling of each, what it is and the spellings of its parts.
    made: BTreeMap<String, (Made, Vec<String>)>,
    /// [`Boxing`]'s sets of definitions, likewise.
    defs: Vec<BTreeSet<String>>,
    /// [`Boxing`]'s flags, likewise.
    flags: Vec<bool>,
    /// A cycle collection looks into dynamic values, and the `any` tables say how
    /// (`CycleCapable::any_walked`).
    any_walked: bool,
    /// A cycle collection may run code of the program (`CycleCapable::runs_code`).
    collections_run_code: bool,
    any_call_keys: BTreeSet<String>,
    any_write_keys: BTreeSet<String>,
    /// The proxy sets, of a program that makes proxies and has no lock value (module docs).
    proxies: Option<ProxySeed>,
    /// The program was lowered without the `await` steps, which nothing in it observes
    /// (await_order.rs): the next version starts so, and is lowered again with them where
    /// something of it does (`lower_program_kept`).
    pub(crate) no_await_steps: bool,
    /// The implementation tables of each interface (its name) that the trace glue dispatches on:
    /// their implementation's index and type. Not compared: no live value carries them.
    iface_tables: Vec<(String, u32, String)>,
    /// The sets never seeded but compared ([`CountedSeed::representation_change`]): live values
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
    known: FxHashSet<String>,
    /// The program's types and signatures, compared only.
    shapes: Shapes,
}

/// What a type of [`CountedSeed::made`] is, of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Made {
    /// The class of this name at its type arguments.
    Class(String),
    Array,
    Option(Nothing),
    Tuple,
    /// The type of a function: its parameters, its result and what it throws (one that throws
    /// nothing is lowering's own where the program's says it may); `rest`: the last is a rest
    /// parameter.
    Function {
        rest: bool,
    },
}

/// The types and class hierarchies that may hold a proxy, and what finding them again would
/// start from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ProxySeed {
    roots: BTreeSet<String>,
    types: BTreeSet<String>,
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
const FLAG_COUNT: usize = 23;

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
];

impl CountedSeed {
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

    /// Why values the program lowered as `self` made would not fit code lowered as `next`, the
    /// next version (`velt dev` restarts then instead of swapping, #2653): a type or class both
    /// versions have that one counts and the other does not (the old code frees or reads an
    /// object by a count that is not there), or a program-wide choice such as whether closures
    /// carry an identity (`fn_identity`, which decides whether a closure has an environment to
    /// drop), or a type whose values one version made and the other reads: a class with a field of
    /// another type, a function with another signature (shapes.rs). `None` when every value of the running program is represented the same in `next`.
    pub fn representation_change(&self, next: &CountedSeed) -> Option<String> {
        let both = |name: &&String| self.known.contains(*name) && next.known.contains(*name);
        let sets = (self.types.iter().zip(&next.types).zip(TYPE_SETS))
            .filter_map(|((a, b), what)| Some((a, b, what?)))
            .chain((self.defs.iter().zip(&next.defs).zip(DEF_SETS)).map(|((a, b), w)| (a, b, w)))
            .chain(
                (self
                    .unseeded_types
                    .iter()
                    .zip(&next.unseeded_types)
                    .zip(UNSEEDED_SETS))
                .map(|((a, b), w)| (a, b, w)),
            )
            .chain(
                (self
                    .unseeded_defs
                    .iter()
                    .zip(&next.unseeded_defs)
                    .zip(UNSEEDED_SETS))
                .map(|((a, b), w)| (a, b, w)),
            )
            .chain([(
                &self.keeping,
                &next.keeping,
                "given properties it doesn't declare",
            )]);
        for (before, after, what) in sets {
            let mut changed: Vec<&String> =
                before.symmetric_difference(after).filter(both).collect();
            changed.sort();
            if let Some(name) = changed.first() {
                let shown = shown_name(name);
                return Some(match after.contains(*name) {
                    true => format!("{shown} is now {what}"),
                    false => format!("{shown} is no longer {what}"),
                });
            }
        }
        if self.unseeded_flags != next.unseeded_flags {
            return Some("whether `object` values can be held weakly changed".to_string());
        }
        if self.any_walked != next.any_walked {
            return Some("the `any` tables' trace slot changed".to_string());
        }
        (self.flags.iter().zip(&next.flags).zip(FLAGS))
            .find(|((a, b), _)| a != b)
            .map(|(_, what)| format!("{what} changed"))
            .or_else(|| self.shapes.change(&next.shapes))
    }

    /// Names nothing (the first version's, or a program that counts nothing): nothing to add.
    pub(in crate::lower) fn is_empty(&self) -> bool {
        self.types.iter().all(BTreeSet::is_empty)
            && self.defs.iter().all(BTreeSet::is_empty)
            && !self.flags.contains(&true)
            && self.any_call_keys.is_empty()
            && self.any_write_keys.is_empty()
            && self.proxies.is_none()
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

impl Boxing {
    /// Whether an `RwLock` `read` may have been made exclusive by the seed: the program has a
    /// lock value and a weak or proxy fact, which `close_weak` and `close_proxies` build by
    /// walking counted types, seeded ones included, and which `lock_reach` turns into an
    /// exclusive read. A lowering that started from a seed and ends so is done again without it
    /// (`lower_program_seeded`): rare, and it costs that program the passes the seed saved.
    pub(in crate::lower) fn locks_may_follow_seed(&self) -> bool {
        !self.lock_values.is_empty()
            && (self.weak_object.get()
                || !self.weak_roots.is_empty()
                || !self.weak.is_empty()
                || !self.proxy_roots.is_empty()
                || !self.proxy_types.is_empty()
                || self.proxy_class.get().is_some())
    }
}

impl Cx<'_> {
    /// `b` as a seed for the next version of the program.
    pub(in crate::lower) fn seed(&self, b: &Boxing) -> CountedSeed {
        // Every field, so that a new one cannot be forgotten here.
        let Boxing {
            roots,
            boxes,
            interior,
            identity_dyns,
            any_identity,
            fn_identity,
            fn_wrappers,
            callable_anys,
            rest_wrappers,
            generic_any,
            any_writes,
            any_try_writes,
            any_members,
            fn_props,
            any_has,
            shared_fns,
            cycle_walks,
            any_delete,
            array_owners,
            any_keys,
            any_reflect,
            any_named_reads,
            any_number,
            // Not seeded: found again by each lowering (it enters a context in `run`), so a program
            // that uses contexts costs a reload one more pass.
            contexts: _,
            any_applies,
            set_fns,
            any_promise_types,
            any_never_calls,
            any_call_keys,
            any_write_keys,
            recursive,
            transferred,
            // Not seeded: whether a class or type is weak-capable decides whether an `RwLock` read
            // of it is exclusive (locks.rs `lock_reach`), which is behavior (module docs). Each
            // lowering finds them again; the seed records them only to compare versions
            // (`unseeded_types`).
            weak_roots,
            weak_graph_roots,
            weak,
            weak_object,
            weak_graph: _,
            // Seeded by its class hierarchies, which the allocation, release and free of a tracked
            // class read (`Cx::tracked_class`): the rest no code reads (`ClosedCycles`). None
            // where the build didn't compute the set.
            cycles,
            // Not seeded: found again from each lowering's closures, like the weak sets.
            env_traced: _,
            weak_envs: _,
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
            read_indirect,
        } = b;
        let o = record::between();
        let types = |s: &mut dyn Iterator<Item = &TyId>| s.map(|t| self.type_key(*t)).collect();
        let defs = |s: &mut dyn Iterator<Item = &DefId>| {
            s.filter_map(|d| self.seed_def_name(*d)).collect()
        };
        let flags: [bool; FLAG_COUNT] = [
            any_identity.get(),
            fn_identity.get(),
            generic_any.get(),
            any_writes.get(),
            fn_props.get(),
            any_has.get(),
            shared_fns.get(),
            any_delete.get(),
            any_keys.get(),
            any_reflect.get(),
            any_named_reads.get(),
            any_number.get(),
            read_indirect.get(),
            any_members.get(),
            fn_wrappers.get(),
            any_applies.get(),
            any_promise_types.get(),
            any_try_writes.get(),
            array_owners.get(),
            rest_wrappers.get(),
            cycle_walks.get(),
            any_never_calls.get(),
            callable_anys.get(),
        ];
        let proxies = proxies_anywhere.get() && lock_values.is_empty();
        let held = [
            boxes,
            interior,
            identity_dyns,
            transferred,
            array_views,
            direct_fns,
            proxy_types,
        ];
        let held = held.into_iter().flat_map(|s| s.all(o));
        let mut tables: Vec<(String, u32, String)> = (iface_traced.whole(o).iter())
            .filter_map(|(d, of)| Some((self.seed_def_name(*d)?, of)))
            .flat_map(|(d, of)| of.iter().map(move |(i, t)| (d.clone(), *i, *t)))
            .map(|(d, i, t)| (d, i, self.type_key(t)))
            .collect();
        tables.sort();
        let traced = built_classes.whole(o).iter();
        let traced = traced.chain(iface_traced.whole(o).values().flatten().map(|(_, t)| t));
        let made = self.made_types(held.chain(proxy_traced.all(o)).chain(traced).copied());
        CountedSeed {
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
            iface_tables: tables,
            defs: vec![
                defs(&mut roots.all(o)),
                defs(&mut recursive.all(o)),
                defs(&mut dyn_to_any.all(o)),
                defs(&mut lock_roots.all(o)),
                defs(&mut cycles.0.iter().flat_map(|c| c.walked.iter())),
                defs(&mut any_held.all(o)),
            ],
            flags: flags.to_vec(),
            any_walked: cycles.0.as_ref().is_some_and(|c| c.any_walked),
            collections_run_code: cycles.0.as_ref().is_some_and(|c| c.runs_code),
            any_call_keys: any_call_keys.all(o).cloned().collect(),
            any_write_keys: any_write_keys.all(o).cloned().collect(),
            proxies: proxies.then(|| ProxySeed {
                roots: defs(&mut proxy_roots.all(o)),
                types: types(&mut proxy_types.all(o)),
                traced: types(&mut proxy_traced.all(o)),
                hooks: self.hir.hooks_demanded().set().clone(),
            }),
            no_await_steps: self.no_await_steps,
            unseeded_types: vec![types(&mut weak.all(o)), types(&mut proxy_types.all(o))],
            unseeded_defs: vec![
                defs(&mut weak_roots.all(o)),
                defs(&mut proxy_roots.all(o)),
                defs(&mut weak_graph_roots.all(o)),
            ],
            unseeded_flags: vec![weak_object.get()],
            keeping: self.keeping_types(),
            known: self.known_names(),
            shapes: self.shapes(),
        }
    }

    /// The names of the program's types whose objects keep extra keys ([`CountedSeed::keeping`]);
    /// those made around a placeholder of an earlier pass left out, as in [`Self::known_names`].
    fn keeping_types(&self) -> BTreeSet<String> {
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

    /// Every type key and definition name of the program ([`CountedSeed::known`]). Types made
    /// in an earlier pass around one of its shape placeholders are left out: no value has them.
    fn known_names(&self) -> FxHashSet<String> {
        let (stale, o) = (self.stale_ph_types(), record::between());
        let mut known: FxHashSet<String> = (0..self.types.len())
            .filter(|&i| !stale.get(i).copied().unwrap_or(true))
            .map(|i| self.type_key(TyId(i as u32)))
            .collect();
        known.extend(
            (0..self.hir.all_defs(o).len()).filter_map(|i| self.seed_def_name(DefId(i as u32))),
        );
        known
    }

    /// `b` with what `seed` names that this program has added: the counted types the first
    /// pass starts from.
    pub(in crate::lower) fn with_seed(&mut self, mut b: Boxing, seed: &CountedSeed) -> Boxing {
        if seed.is_empty() {
            return b;
        }
        // Several may have one name: the object literals that implement one interface.
        let mut defs: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        for d in (0..self.hir.all_defs(record::between()).len()).map(|i| DefId(i as u32)) {
            if let Some(name) = self.seed_def_name(d) {
                defs.entry(name).or_default().push(d);
            }
        }
        let tys = self.seed_types(seed, &defs);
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
        b.array_views.extend(t(4, Holds::Array));
        b.lock_values.extend(t(5, Holds::Any));
        b.lock_boxes.extend(t(6, Holds::Boxed));
        b.set_fns.extend(t(7, Holds::Object));
        b.record_views.extend(t(8, Holds::Record));
        b.frozen_arrays.extend(t(9, Holds::Array));
        b.tuple_views.extend(t(10, Holds::Tuple));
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
        if self.collects_cycles() {
            let mut built = t(13, Holds::Class);
            built.sort_by_key(|t| t.0);
            b.built_classes.set(built);
            let mut tables: FxHashMap<DefId, Vec<(u32, TyId)>> = FxHashMap::default();
            for (d, i, t) in &seed.iface_tables {
                if let (Some([d]), Some([t])) = (
                    defs.get(d).map(Vec::as_slice),
                    tys.get(t).map(Vec::as_slice),
                ) {
                    tables.entry(*d).or_default().push((*i, *t));
                }
            }
            for of in tables.values_mut() {
                of.sort_by_key(|&(i, t)| (i, t.0));
            }
            b.iface_traced.set(tables);
        }
        // Not the recursive object types (1): `Boxing::initial` finds them.
        let d = |i: usize, what: HoldsDefs| named_defs(seed.defs.get(i), what);
        b.roots.extend(d(0, HoldsDefs::Roots));
        b.dyn_to_any.extend(d(2, HoldsDefs::Ifaces));
        b.lock_roots.extend(d(3, HoldsDefs::Roots));
        b.any_held.extend(d(5, HoldsDefs::Roots));
        let cycle_roots = d(CYCLE_CAPABLE, HoldsDefs::Roots);
        if !cycle_roots.is_empty() {
            let cycles = b.cycles.0.get_or_insert_with(Default::default);
            cycles.walked.extend(cycle_roots.iter().copied());
            cycles.any_walked |= seed.any_walked;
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
        ];
        for (flag, &seeded) in flags.into_iter().zip(&seed.flags) {
            *flag |= seeded;
        }
        b.any_call_keys.extend(seed.any_call_keys.iter().cloned());
        b.any_write_keys.extend(seed.any_write_keys.iter().cloned());
        let hooks = self.hir.hooks_demanded().set();
        let class = self.find_proxy_class();
        let proxies = (seed.proxies.as_ref()).filter(|p| class.is_some() && p.hooks.within(hooks));
        if let Some(p) = proxies {
            b.proxies_anywhere.set(true);
            b.proxy_class.set(class);
            (b.proxy_roots).extend(named_defs(Some(&p.roots), HoldsDefs::Roots));
            (b.proxy_types).extend(named(Some(&p.types), Holds::Proxiable));
            (b.proxy_traced).extend(named(Some(&p.traced), Holds::Any));
        }
        b
    }

    /// The types of this program that `seed` names, by name: the one lowering uses of those
    /// spelled alike. A twin (`TyTable::twin`) is spelled as the type it stands for, and an
    /// object type as every other of its shape (`Cx::canon`): taking another one of them left
    /// the one lowering asks about uncounted, for a second pass to find.
    fn seed_types(
        &mut self,
        seed: &CountedSeed,
        defs: &FxHashMap<String, Vec<DefId>>,
    ) -> FxHashMap<String, Vec<TyId>> {
        let proxies = (seed.proxies.iter()).flat_map(|p| p.types.iter().chain(&p.traced));
        let parts = seed.made.values().flat_map(|(_, parts)| parts);
        let tables = seed.iface_tables.iter().map(|(.., t)| t);
        let wanted: FxHashSet<&String> = (seed
            .types
            .iter()
            .flatten()
            .chain(proxies)
            .chain(parts)
            .chain(tables))
        .collect();
        let named: Vec<(String, TyId)> = (0..self.types.len())
            .map(|i| TyId(i as u32))
            .filter(|&t| self.types.get(self.raw_kind(t)) == Some(t))
            .map(|t| (self.type_key(t), t))
            .filter(|(name, _)| wanted.contains(&name))
            .collect();
        let mut found: FxHashMap<String, Vec<TyId>> = FxHashMap::default();
        for (name, t) in named {
            let t = self.canon(t);
            let all = found.entry(name).or_default();
            if !all.contains(&t) {
                all.push(t);
            }
        }
        // A part may be one of them itself: until no more can be made.
        loop {
            let n = found.len();
            for (name, (what, parts)) in &seed.made {
                if found.contains_key(name) {
                    continue;
                }
                // None of a name that two types have: which one it was made of isn't known.
                let one = |p: &String| match found.get(p).map(Vec::as_slice) {
                    Some([t]) => Some(*t),
                    _ => None,
                };
                let parts: Option<Vec<TyId>> = parts.iter().map(one).collect();
                let kind = parts.and_then(|parts| self.made_kind(what, parts, defs));
                if let Some(kind) = kind {
                    let t = self.intern(kind);
                    let t = self.canon(t);
                    found.insert(name.clone(), vec![t]);
                }
            }
            if found.len() == n {
                return found;
            }
        }
    }

    /// The type that is `what` of `parts` in this program, if it is one.
    fn made_kind(
        &self,
        what: &Made,
        parts: Vec<TyId>,
        defs: &FxHashMap<String, Vec<DefId>>,
    ) -> Option<TyKind> {
        Some(match (what, parts.as_slice()) {
            (Made::Class(name), _) => {
                let &[d] = defs.get(name)?.as_slice() else {
                    return None;
                };
                let velt_sema::hir::Def::Adt(a) = self.hir.def(d) else {
                    return None;
                };
                // The class may have other type parameters in this version.
                (a.generics as usize == parts.len()).then_some(())?;
                TyKind::Adt(d, parts)
            }
            (Made::Array, &[e]) => TyKind::Array(e),
            (Made::Option(n), &[e]) => TyKind::Option(e, *n),
            (Made::Tuple, _) => TyKind::Tuple(parts),
            (Made::Function { rest }, [params @ .., ret, throws]) => TyKind::FnPtr {
                params: params.to_vec(),
                ret: *ret,
                throws: *throws,
                rest: *rest,
            },
            _ => return None,
        })
    }

    /// [`CountedSeed::made`] of `types`: those lowering made, and those among their parts.
    fn made_types(
        &self,
        types: impl Iterator<Item = TyId>,
    ) -> BTreeMap<String, (Made, Vec<String>)> {
        let mut out = BTreeMap::new();
        let mut work: Vec<TyId> = types.collect();
        while let Some(t) = work.pop() {
            if (t.0 as usize) < self.hir.types().len() {
                continue;
            }
            let (what, parts) = match self.raw_kind(t) {
                TyKind::Adt(d, args) if !args.is_empty() => match self.seed_def_name(*d) {
                    Some(name) => (Made::Class(name), args.clone()),
                    None => continue,
                },
                TyKind::Array(e) => (Made::Array, vec![*e]),
                TyKind::Option(e, n) => (Made::Option(*n), vec![*e]),
                TyKind::Tuple(es) => (Made::Tuple, es.clone()),
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest,
                } => {
                    let parts = params.iter().chain([ret, throws]).copied().collect();
                    (Made::Function { rest: *rest }, parts)
                }
                _ => continue,
            };
            if let std::collections::btree_map::Entry::Vacant(e) = out.entry(self.type_key(t)) {
                e.insert((what, parts.iter().map(|&p| self.type_key(p)).collect()));
                work.extend(parts);
            }
        }
        out
    }

    /// Whether the lowering of this pass, started from a seed, has to be done again without it: a
    /// lock's `read` may follow the seed ([`Boxing::locks_may_follow_seed`]), or the seed's
    /// program made proxies and this one makes none (module docs).
    pub(in crate::lower) fn seed_outlived(&self, next: &Boxing) -> bool {
        next.locks_may_follow_seed()
            || (next.proxies_anywhere.get() && !self.makes_proxies_anywhere())
    }

    /// A definition's name in a seed: its qualified name, when it has one that names it alone
    /// (not an anonymous object type, which is structural and `recursive_objects` finds again).
    fn seed_def_name(&self, d: DefId) -> Option<String> {
        use velt_sema::hir::{AdtKind, Def};
        match self.hir.all_defs(record::between()).get(d.0 as usize)? {
            Def::Adt(a) if a.kind == AdtKind::Anon => None,
            Def::Adt(a) => Some(format!("adt {}", a.name)),
            Def::Enum(e) => Some(format!("enum {}", e.name)),
            Def::Interface(i) => Some(format!("iface {}", i.name)),
            Def::Fn(f) => Some(format!("fn {}", f.name)),
            _ => None,
        }
    }
}

/// A seed name as a restart reason shows it: `class Node` for `adt Node`.
fn shown_name(name: &str) -> String {
    match name.split_once(' ') {
        Some(("adt", n)) => format!("class {n}"),
        Some(("iface", n)) => format!("interface {n}"),
        _ => name.to_string(),
    }
}
