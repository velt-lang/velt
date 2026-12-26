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
//! `dyn_types`) and the proxy sets. The weak sets are carried only for a build
//! ([`CountedSeed::for_build`]): `velt dev` finds them again to tell whether its live objects fit.
//! The proxy sets are carried ([`ProxySeed`]): each pass finds the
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

use std::collections::BTreeSet;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::HookSet;
use velt_sema::hir::{DefId, Nothing, TyId, TyKind};

mod made;
mod names;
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
use names::Names;

/// The counted types of a lowered program, in a form that outlives its type table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountedSeed {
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
    /// What the trace glue looks into: the closures function values may hold, of a program with the
    /// cycle collector or weak maps, and for a build the rest of what weak maps need. Not compared: an
    /// environment that isn't found is left out.
    traced: Option<traced::TracedSeed>,
    /// For a build, where no live value has a representation: what is weak-capable is carried too
    /// (`unseeded_types` and the two after it), not only compared.
    pub(in crate::lower) for_build: bool,
    /// What the lowering asked for (`Cx::asks`), of a build.
    pub(in crate::lower) asks: Vec<bool>,
    /// The lowering it is of started from a seed.
    pub(in crate::lower) started: bool,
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
    /// The names of definitions it has.
    fn def_names(&self) -> impl Iterator<Item = &String> {
        let made = self.made.iter().filter_map(|(_, what, _)| match what {
            Made::Class(n) | Made::Iface(n) => Some(n),
            _ => None,
        });
        let sets = self.defs.iter().chain(&self.unseeded_defs).flatten();
        sets.chain(self.proxies.iter().flat_map(|p| &p.roots))
            .chain(self.iface_tables.iter().map(|(d, ..)| d))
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

    /// TRIAL: what either tells; the closures of generic code by name are kept of both.
    pub fn union(mut self, o: &CountedSeed) -> CountedSeed {
        fn sets(a: &mut Vec<BTreeSet<String>>, b: &[BTreeSet<String>]) {
            a.resize(a.len().max(b.len()), BTreeSet::new());
            for (a, b) in a.iter_mut().zip(b) {
                a.extend(b.iter().cloned());
            }
        }
        sets(&mut self.types, &o.types);
        sets(&mut self.defs, &o.defs);
        sets(&mut self.unseeded_types, &o.unseeded_types);
        sets(&mut self.unseeded_defs, &o.unseeded_defs);
        for m in &o.made {
            if !self.made.iter().any(|n| n.0 == m.0) {
                self.made.push(m.clone());
            }
        }
        let bits = |a: &mut Vec<bool>, b: &[bool]| {
            a.resize(a.len().max(b.len()), false);
            a.iter_mut().zip(b).for_each(|(a, b)| *a |= b);
        };
        bits(&mut self.flags, &o.flags);
        bits(&mut self.unseeded_flags, &o.unseeded_flags);
        bits(&mut self.asks, &o.asks);
        self.any_walked |= o.any_walked;
        self.collections_run_code |= o.collections_run_code;
        self.any_call_keys.extend(o.any_call_keys.iter().cloned());
        self.any_write_keys.extend(o.any_write_keys.iter().cloned());
        self.no_await_steps &= o.no_await_steps;
        self.for_build |= o.for_build;
        for t in &o.iface_tables {
            if !self.iface_tables.contains(t) {
                self.iface_tables.push(t.clone());
            }
        }
        if let Some(b) = &o.traced {
            let a = self.traced.get_or_insert_with(Default::default);
            a.weak |= b.weak;
            for (k, of) in &b.envs {
                match a.envs.iter_mut().find(|(n, _)| n == k) {
                    Some((_, have)) => {
                        for c in of {
                            if !have.contains(c) {
                                have.push(c.clone());
                            }
                        }
                    }
                    None => a.envs.push((k.clone(), of.clone())),
                }
            }
            for f in &b.frames {
                if !a.frames.contains(f) {
                    a.frames.push(f.clone());
                }
            }
        }
        self
    }

    /// Whether the lowering this is of started from another one's seed (and wasn't done again
    /// without it).
    pub fn is_started(&self) -> bool {
        self.started
    }

    /// A seed that counts these classes, for the tests of who keeps one.
    pub fn for_test(classes: impl Iterator<Item = String>, started: bool) -> CountedSeed {
        CountedSeed {
            defs: vec![classes.collect()],
            flags: vec![false; FLAG_COUNT],
            started,
            ..CountedSeed::default()
        }
    }

    /// How many types and definitions it counts.
    pub fn count(&self) -> usize {
        self.types.iter().chain(&self.defs).map(BTreeSet::len).sum()
    }

    /// Tells nothing (the first version's, or a program that counts nothing): nothing to add.
    pub fn is_empty(&self) -> bool {
        self.types.iter().all(BTreeSet::is_empty)
            && self.defs.iter().all(BTreeSet::is_empty)
            && !self.flags.contains(&true)
            && self.any_call_keys.is_empty()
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
    pub(in crate::lower) fn seed(&self, b: &Boxing) -> CountedSeed {
        CountedSeed {
            keeping: self.keeping_types(),
            known: self.known_names(),
            shapes: self.shapes(),
            ..self.names_in(b, &Names::default())
        }
    }

    /// `b` as the start of the program's next build (`crate::lower_started`): the seed without
    /// what only tells two versions apart.
    pub(in crate::lower) fn start(&self, b: &Boxing) -> CountedSeed {
        self.names_in(b, &self.numbered_names())
    }

    /// The names of what `b` holds.
    fn names_in(&self, b: &Boxing, names: &Names) -> CountedSeed {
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
            // Not seeded: whether a class or type is weak-capable decides whether an `RwLock` read
            // of it is exclusive (locks.rs `lock_reach`), which is behavior (module docs). Each
            // lowering finds them again; the seed records them only to compare versions
            // (`unseeded_types`).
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
        let mut tables: Vec<(String, u32, String)> = (iface_traced.whole(o).iter())
            .filter_map(|(d, of)| Some((self.seed_def_name(*d, names)?, of)))
            .flat_map(|(d, of)| of.iter().map(move |(i, t)| (d.clone(), *i, *t)))
            .map(|(d, i, t)| (d, i, self.seed_type_name(t, names)))
            .collect();
        tables.sort();
        let traced = built_classes.whole(o).iter();
        let traced = traced.chain(iface_traced.whole(o).values().flatten().map(|(_, t)| t));
        let made = held.chain(proxy_traced.all(o)).chain(traced).copied();
        let made = made.chain(traced::env_types(env_traced.whole(o)));
        let made = self.made_types(made, names);
        let looks = weak_graph.get() || !env_traced.whole(o).is_empty();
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
            flags: flags(b).to_vec(),
            any_walked: cycles.0.as_ref().is_some_and(|c| c.any_walked),
            collections_run_code: cycles.0.as_ref().is_some_and(|c| c.runs_code),
            any_call_keys: any_call_keys.all(o).cloned().collect(),
            any_write_keys: any_write_keys.all(o).cloned().collect(),
            proxies: proxies.then(|| ProxySeed {
                anywhere,
                roots: defs(&mut proxy_roots.all(o)),
                types: types(&mut proxy_types.all(o)),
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
            ..CountedSeed::default()
        }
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
            (0..self.hir.all_defs(o).len()).filter_map(|i| self.plain_def_name(DefId(i as u32))),
        );
        known
    }

    /// `b` with what `seed` names that this program has added: the counted types the first
    /// pass starts from.
    pub(in crate::lower) fn with_seed(&mut self, mut b: Boxing, seed: &CountedSeed) -> Boxing {
        if seed.is_empty() {
            return b;
        }
        let names = match seed.for_build {
            true => self.numbered_names(),
            false => Names::default(),
        };
        let mut defs: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        let mentioned = self.mentioned(seed.def_names());
        for d in (0..self.hir.all_defs(record::between()).len()).map(|i| DefId(i as u32)) {
            if !mentioned.has(d) || !self.lives(d) {
                continue;
            }
            if let Some(name) = self.seed_def_name(d, &names) {
                defs.entry(name).or_default().push(d);
            }
        }
        let tys = self.seed_types(seed, &defs, &names);
        // The number of an implementation is each program's own.
        let mut placed: Vec<(DefId, u32, TyId)> = vec![];
        for (d, i, t) in &seed.iface_tables {
            let (Some([d]), Some([t])) = (
                defs.get(d).map(Vec::as_slice),
                tys.get(t).map(Vec::as_slice),
            ) else {
                continue;
            };
            let fit: Vec<u32> = (self.impls_of(*d).iter().copied())
                .filter(|&i| self.implementor(i, *t).is_some())
                .collect();
            let same = fit.contains(i).then_some(*i);
            placed.extend((same.or(fit.first().copied())).map(|i| (*d, i, *t)));
        }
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
        let weak = (seed.traced.as_ref()).filter(|t| seed.for_build && t.weak);
        if self.collects_cycles() || weak.is_some() {
            let mut built = t(13, Holds::Class);
            built.sort_by_key(|t| t.0);
            b.built_classes.set(built);
            let mut tables: FxHashMap<DefId, Vec<(u32, TyId)>> = FxHashMap::default();
            for (d, i, t) in placed {
                tables.entry(d).or_default().push((i, t));
            }
            for of in tables.values_mut() {
                of.sort_by_key(|&(i, t)| (i, t.0));
            }
            b.iface_traced.set(tables);
            if let Some(traced) = &seed.traced {
                b.env_traced
                    .set(self.envs_of_seed(&traced.envs, &tys, &defs));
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
        // Those of what starts a transfer to another thread: only where something of this program does.
        let many = (self.hir.hooks_demanded()).contains(velt_common::std_hooks::hook_index::many_push);
        for (i, (flag, &seeded)) in flags.into_iter().zip(&seed.flags).enumerate() {
            let transfers = matches!(FLAGS[i], "the transfer entries of environments" | "the scoped many-threads walk of values that can hold cycles");
            *flag |= seeded && (many || !transfers);
        }
        (b.any_call_keys).extend(self.called_of(seed).into_iter().cloned());
        b.any_write_keys.extend(seed.any_write_keys.iter().cloned());
        if seed.for_build {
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
        }
        let hooks = self.hir.hooks_demanded().set();
        let class = self.find_proxy_class();
        let proxies = (seed.proxies.as_ref()).filter(|p| class.is_some() && p.hooks.within(hooks));
        if let Some(p) = proxies {
            b.proxies_anywhere.set(p.anywhere);
            b.proxy_class.set(class);
            (b.proxy_roots).extend(named_defs(Some(&p.roots), HoldsDefs::Roots));
            (b.proxy_types).extend(named(Some(&p.types), Holds::Proxiable));
            (b.proxy_traced).extend(named(Some(&p.traced), Holds::Any));
        }
        if seed.for_build {
            // A lock that the shape of its value makes exclusive is so before any pass says it.
            let locks: Vec<TyId> = b.lock_values.all(record::between()).copied().collect();
            for v in locks {
                if !self.lock_reach_by(None, v, &mut vec![]) {
                    b.lock_exclusive.insert(v);
                }
            }
        }
        b
    }

    /// Is `d` no class that live code never meets?
    pub(in crate::lower) fn lives(&self, d: DefId) -> bool {
        use velt_sema::hir::{AdtKind, Def};
        let class = matches!(self.hir.def(d), Def::Adt(a) if a.kind != AdtKind::Anon);
        let said = velt_sema::LIVE_SAID.lock().expect("ICE: LIVE_SAID");
        !class || said.as_ref().is_none_or(|(_, live)| live.contains(&d))
    }

    /// The names of `seed` called through `any`; of those std's code notes for itself (after U+0001) the
    /// ones live code of this program notes.
    fn called_of<'s>(&self, seed: &'s CountedSeed) -> Vec<&'s String> {
        let said = velt_sema::LIVE_SAID.lock().expect("ICE: LIVE_SAID");
        let noted = |n: &str| said.as_ref().is_none_or(|(names, _)| names.iter().any(|x| x == n));
        (seed.any_call_keys.iter())
            .filter(|k| k.strip_prefix('\u{1}').is_none_or(noted))
            .collect()
    }

    /// Are all classes `t` names met by live code?
    pub(in crate::lower) fn type_lives(&self, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Adt(d, xs) => self.lives(*d) && xs.iter().all(|&x| self.type_lives(x)),
            TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => xs.iter().all(|&x| self.type_lives(x)),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) => {
                self.type_lives(*x)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.type_lives(*a) && self.type_lives(*b)
            }
            _ => true,
        }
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
    ]
}

/// A seed name as a restart reason shows it: `class Node` for `adt Node`.
fn shown_name(name: &str) -> String {
    match name.split_once(' ') {
        Some(("adt", n)) => format!("class {n}"),
        Some(("iface", n)) => format!("interface {n}"),
        _ => name.to_string(),
    }
}
