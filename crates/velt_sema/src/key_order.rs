//! The order a struct or object type's keys are listed in (`Object.keys`, `for...in`,
//! `console.log`; #1593). JavaScript lists an object's string keys in the order they were added;
//! a literal adds them in the order it writes them. Sema notes that order for every literal of
//! such a type (`hir::Program::key_orders`); here the orders of all the program's literals, std's
//! among them, are merged into one per type, the order every literal agrees with. A key no
//! literal writes (an optional one) comes last, as JavaScript adds it later, by an assignment or
//! a parse; when the written keys keep their declaration order, so does the type.
//!
//! The order can differ between objects of one type when its literals disagree (one writes
//! `a, b`, another `b, a`) or when code assigns one of its optional fields (`b.p = 2`, a
//! `delete`: an absent key that becomes present goes last, so the order depends on what ran;
//! a write through `any` counts for the types it may reach, [`note_dynamic_writes`];
//! sema notes each such assignment as an [`OPTIONAL_WRITE`] entry). Such a type is
//! **per-object** ([`KeyOrders::per_object`]): each object carries its own order in a hidden word
//! lowering adds to its layout. A type that cannot carry one ([`key_orders`]' `eligible`, or more
//! than [`MAX_PER_OBJECT_KEYS`] keys) keeps its declaration order. A type `JSON.parse<T>` reads
//! is per-object too ([`PARSED`]): its objects list their keys in the order of the text.
//!
//! A spread literal (`{ ...a, k: v }`) adds its keys in the order of its plan ([`SPREAD_PLAN`]):
//! each source's keys in the order its object lists them, a key written in its place, a key
//! added again keeping its first place. Its type takes the order the plan gives from its
//! sources' orders (merged with its other literals'), or is per-object when a source's type is;
//! lowering then builds each such object's word from its sources' words at run time.

use crate::hir::DefId;
use crate::object_copies::Write;
use rustc_hash::{FxHashMap, FxHashSet};

/// The types whose keys are listed in an order other than their declaration's: the field
/// indices in that order; and the types whose order is each object's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyOrders {
    orders: FxHashMap<DefId, Vec<u32>>,
    per_object: FxHashSet<DefId>,
}

impl KeyOrders {
    /// The field indices of `d` in the order its keys are listed, when that is not their
    /// declaration order and the same for every object of `d`.
    pub fn of(&self, d: DefId) -> Option<&[u32]> {
        self.orders.get(&d).map(Vec::as_slice)
    }

    /// Does each object of `d` carry its own key order (module docs)?
    pub fn per_object(&self, d: DefId) -> bool {
        self.per_object.contains(&d)
    }
}

/// The entry sema notes for an assignment of an optional field (module docs).
pub const OPTIONAL_WRITE: [u32; 1] = [u32::MAX];

/// The entry sema notes for a type `JSON.parse<T>` reads ([`note_parsed`]): its objects list
/// their keys in the order of the text, each its own.
pub const PARSED: [u32; 3] = [u32::MAX, u32::MAX, u32::MAX];

/// The most keys a per-object order holds: 4 bits per field index after a 4-bit count, in a
/// `u64`.
pub const MAX_PER_OBJECT_KEYS: usize = 15;

/// May objects of `a` carry their own key order (module docs)? Not a class (its constructor
/// adds every field, in declaration order), a declared `struct` (a value compared and hashed by
/// content) or a C struct (C's layout).
pub fn may_carry_order(a: &crate::hir::AdtDef) -> bool {
    a.kind != crate::hir::AdtKind::Class && !a.declared_struct && !a.c_struct
}

/// What [`ordered_class_roots`] needs to know of a class.
pub struct ClassFacts {
    /// The class its chain of base classes starts at below the standard library's: itself when
    /// it has no base class or extends a std class ([`classes_of_ordered_roots`]).
    pub root: DefId,
    /// The rank slots its objects' order record needs ([`class_order_slots`]).
    pub slots: usize,
    /// It declares a field without defining it (`declare x?: T`, a bodyless `m?(): R`;
    /// `FieldDef::declared_only`).
    pub declares: bool,
    /// A standard library class, whose layout stays the one std's code was built for.
    pub std: bool,
}

/// The rank slots a class's word holds in its first `u64` (4 bits each after a 4-bit count):
/// a hierarchy that needs more takes wider ranks and more words (velt_vir `class_order.rs`).
pub const MAX_CLASS_ORDER_SLOTS: usize = 15;

/// The rank slots of a class whose chain of classes, from the root down, gives `levels`: per
/// class, how many fields it adds that it defines and how many it only declares. Each class
/// below the root that defines fields has one (its fields come after what ran before its
/// constructor's `super(...)` returned), and each declared field one, whatever the number of
/// fields (velt_vir `class_order.rs`).
pub fn class_order_slots(levels: impl IntoIterator<Item = (usize, usize)>) -> usize {
    let mut n = 0;
    for (k, (defined, declared)) in levels.into_iter().enumerate() {
        n += usize::from(k > 0 && defined > 0) + declared;
    }
    n
}

/// The roots of the class hierarchies whose objects carry their own key order, with the most
/// rank slots a class of each needs: one where some class only declares a field, which Node's
/// object gets when the program assigns it, as its last key, after the fields the constructors
/// defined. Each object of the hierarchy then holds an order record before the root's own fields
/// (velt_vir `class_order.rs`); every other class keeps its layout. Not a standard library
/// class's hierarchy, whose layout std's code was built for (a program's class extending one,
/// `extends Error`, is a root of its own).
pub fn ordered_class_roots(
    classes: impl IntoIterator<Item = ClassFacts>,
) -> FxHashMap<DefId, usize> {
    let mut wanted: FxHashMap<DefId, usize> = FxHashMap::default();
    let (mut declaring, mut barred) = (FxHashSet::default(), FxHashSet::default());
    for c in classes {
        let most = wanted.entry(c.root).or_default();
        *most = (*most).max(c.slots);
        if c.declares {
            declaring.insert(c.root);
        }
        if c.std {
            barred.insert(c.root);
        }
    }
    wanted.retain(|r, _| declaring.contains(r) && !barred.contains(r));
    wanted
}

/// The classes of `hir` whose objects carry their own key order: every class of a hierarchy
/// [`ordered_class_roots`] gives.
pub fn ordered_classes(hir: &crate::hir::Program) -> FxHashSet<DefId> {
    class_order_slot_counts(hir).into_keys().collect()
}

/// [`ordered_classes`], each with the most rank slots a class of its hierarchy needs: the size
/// of the hierarchy's order record (velt_vir `class_order.rs`).
pub fn class_order_slot_counts(hir: &crate::hir::Program) -> FxHashMap<DefId, usize> {
    use crate::hir::{AdtKind, Def, TyKind};
    let prefix = velt_common::std_modules::CANONICAL_PREFIX;
    let class = |d: DefId| match hir.def(d) {
        Def::Adt(a) if a.kind == AdtKind::Class && !a.c_type => {
            let base = match a.base.map(|b| hir.types.kind(b)) {
                Some(TyKind::Adt(b, _)) => Some(*b),
                _ => None,
            };
            let declared = a.fields.iter().filter(|f| f.declared_only).count();
            Some((base, a.fields.len(), declared, a.name.starts_with(prefix)))
        }
        _ => None,
    };
    let ids: Vec<DefId> = (0..hir.defs.len() as u32).map(DefId).collect();
    classes_of_ordered_roots(&ids, class)
}

/// [`ordered_classes`] while bodies are checked (`Ctx::ordered_classes`, found once): the same
/// classes, from what collection found.
pub(crate) fn ordered_classes_in<'a>(cx: &'a mut crate::ctx::Ctx<'_>) -> &'a FxHashSet<DefId> {
    if cx.ordered_classes.is_none() {
        cx.ordered_classes = Some(find_ordered_classes(cx));
    }
    cx.ordered_classes.get_or_insert_with(FxHashSet::default)
}

/// [`ordered_classes_in`], not kept.
pub(crate) fn find_ordered_classes(cx: &crate::ctx::Ctx) -> FxHashSet<DefId> {
    let class = |d: DefId| {
        let a = cx.adt(d).filter(|a| a.kind == crate::hir::AdtKind::Class)?;
        if a.decl.get().is_some_and(|t| t.c_type) {
            return None;
        }
        let base = match a.base.map(|b| cx.ty.kind(b)) {
            Some(crate::hir::TyKind::Adt(b, _)) => Some(*b),
            _ => None,
        };
        let declared = a.fields.iter().filter(|f| f.declared_only).count();
        Some((base, a.fields.len(), declared, cx.scopes[a.module].is_std))
    };
    classes_of_ordered_roots(&cx.adt_defs(), class)
        .into_keys()
        .collect()
}

/// What [`classes_of_ordered_roots`] reads of a class: its base class, its number of fields and
/// of fields it only declares (inherited ones included), and whether it is a standard library
/// class.
type ClassOf = (Option<DefId>, usize, usize, bool);

/// The classes of [`ordered_class_roots`]' hierarchies among the definitions `ids`, `class`
/// giving what it reads of each, with their hierarchy's most rank slots. A hierarchy starts
/// below the standard library's classes: their fields come first, as their constructors define
/// them, and their layout stays.
fn classes_of_ordered_roots(
    ids: &[DefId],
    class: impl Fn(DefId) -> Option<ClassOf>,
) -> FxHashMap<DefId, usize> {
    let user_base = |d: DefId| {
        let b = class(d)?.0?;
        class(b).filter(|c| !c.3).map(|_| b)
    };
    let root = |mut d: DefId| {
        while let Some(b) = user_base(d) {
            d = b;
        }
        d
    };
    // Per class from the root down: the fields it defines and the ones it declares.
    let levels = |mut d: DefId| {
        let mut out = vec![];
        while let Some((base, fields, declared, _)) = class(d) {
            let (bf, bd) = base.and_then(&class).map_or((0, 0), |b| (b.1, b.2));
            let own = fields.saturating_sub(bf);
            let own_declared = declared.saturating_sub(bd);
            out.push((own - own_declared.min(own), own_declared));
            match user_base(d) {
                Some(b) => d = b,
                None => break,
            }
        }
        out.reverse();
        out
    };
    let ids = || ids.iter().copied();
    let roots = ordered_class_roots(ids().filter_map(|d| {
        class(d).map(|(_, _, declared, std)| ClassFacts {
            root: root(d),
            slots: class_order_slots(levels(d)),
            declares: declared > 0,
            std,
        })
    }));
    if roots.is_empty() {
        return FxHashMap::default();
    }
    ids()
        .filter(|&d| class(d).is_some())
        .filter_map(|d| roots.get(&root(d)).map(|&s| (d, s)))
        .collect()
}

/// [`may_carry_order`] while bodies are checked, before `AdtDef`'s flags are made
/// (`finalize`, which they mirror).
pub(crate) fn may_carry_order_in(cx: &crate::ctx::Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let declared_struct =
        a.kind == crate::hir::AdtKind::Struct && a.decl.is_some() && !cx.place_struct(d);
    let c_struct = a.c_struct;
    a.kind != crate::hir::AdtKind::Class && !declared_struct && !c_struct
}

/// A write that isn't an assignment of the type's own field adds an absent optional field last
/// too: one through `any` (`u.p = 2`, `u[k] = v`, `Reflect.set` in a proxy's trap), through the
/// type of a cast, which may be a view of the object, and through an interface. An object type
/// with an optional field such a write may name carries its objects' own order (an
/// [`OPTIONAL_WRITE`] entry) where the write may reach one of them: held as a dynamic value
/// (`crate::element_flow::held_written`), or of a type that implements an interface. The order
/// costs a word in each object. Noted once every body is checked.
pub(crate) fn note_dynamic_writes(cx: &mut crate::ctx::Ctx) {
    let targets = &cx.object_impls.views.targets;
    let all = &cx.object_copies.writes;
    let dynamic: Vec<&Write> = (all.iter())
        .filter(|w| w.dynamic || w.ty.is_some_and(|t| targets.contains(&t)))
        .collect();
    let through_iface: Vec<&Write> = (all.iter())
        .filter(|w| !w.dynamic && w.ty.is_none())
        .collect();
    // An empty name: a key known only at run time.
    let names = |d: DefId, w: &Write| {
        (cx.adt(d).into_iter().flat_map(|a| &a.fields))
            .any(|f| f.optional && (w.name.is_empty() || w.name == f.name))
    };
    let written = |types: &mut dyn Iterator<Item = crate::hir::TyId>, by: &[&Write]| {
        let mut out: Vec<DefId> = types
            .filter_map(|t| match *cx.ty.kind(t) {
                crate::hir::TyKind::Adt(d, _) => Some(d),
                _ => None,
            })
            .filter(|&d| may_carry_order_in(cx, d) && by.iter().any(|w| names(d, w)))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let held = written(&mut cx.object_impls.seen.iter().copied(), &dynamic);
    let mut found = written(&mut cx.impls.iter().map(|i| i.ty), &through_iface);
    if !held.is_empty() {
        let by = crate::element_flow::held_written(cx, &held, &dynamic);
        found.extend(
            (held.iter().zip(by))
                .filter(|(&d, by)| by.iter().any(|w| names(d, w)))
                .map(|(&d, _)| d),
        );
    }
    let notes: Vec<_> = (found.into_iter())
        .map(|d| (d, OPTIONAL_WRITE.to_vec()))
        .collect();
    cx.key_orders.extend(notes);
}

/// The object and struct types the readers of `JSON.parse<T>` build (`readJson<T>`, the
/// generated functions `instances` lists, as `(function, type arguments)`): `T` and the types it
/// holds, through fields, arrays, maps, tuples, options and unions. Each lists the keys of an
/// object read in the order of the text, as Node's does, so each that can carry its own order
/// does (a [`PARSED`] entry); the reader sets the word (`__setKeyOrder`). Noted before the
/// generators' models are made, which say which types carry one.
pub(crate) fn note_parsed(cx: &mut crate::ctx::Ctx, instances: &[(DefId, Vec<crate::hir::TyId>)]) {
    const READER: &str = "velt/encoding/json/generate/read";
    let mut todo: Vec<crate::hir::TyId> = vec![];
    for (d, args) in instances {
        if cx.generator_of(*d).is_some_and(|g| g.spec == READER) {
            todo.extend(args.iter().copied());
        }
    }
    if todo.is_empty() {
        return;
    }
    // Only a type whose order some code may list carries it (key_order_seen.rs).
    let observed = crate::key_order_seen::observed(cx, instances);
    let mut seen: FxHashSet<crate::hir::TyId> = FxHashSet::default();
    let mut marked: FxHashSet<DefId> = FxHashSet::default();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        use crate::hir::TyKind as K;
        match cx.ty.kind(t).clone() {
            K::Adt(d, args) => {
                todo.extend(args.iter().copied());
                if let Some(a) = cx.adt(d) {
                    let fields: Vec<_> = a.fields.iter().map(|f| f.ty).collect();
                    let n = fields.len();
                    for f in fields {
                        let f = cx.subst(f, &args);
                        todo.push(f);
                    }
                    if (2..=MAX_PER_OBJECT_KEYS).contains(&n)
                        && may_carry_order_in(cx, d)
                        && observed.contains(d)
                        && marked.insert(d)
                    {
                        cx.key_orders.push((d, PARSED.to_vec()));
                    }
                } else if let Some(e) = cx.enum_info(d) {
                    let payloads: Vec<_> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    for p in payloads {
                        let p = cx.subst(p, &args);
                        todo.push(p);
                    }
                }
            }
            K::Array(e) | K::Option(e, _) | K::Shared(e) => todo.push(e),
            K::Map(k, v) => todo.extend([k, v]),
            K::Tuple(es) => todo.extend(es),
            _ => {}
        }
    }
}

/// The key orders of the types of `entries` (`hir::Program::key_orders`, module docs), `fields`
/// giving a type's number of fields and `eligible` whether its objects can carry their own order
/// (lowering adds the word to the layout): used by lowering, and by the model generators see
/// (`generated::model`), so `JSON.stringify` writes the keys in the order `Object.keys` lists.
pub fn key_orders(
    entries: &[(DefId, Vec<u32>)],
    fields: impl Fn(DefId) -> usize,
    eligible: impl Fn(DefId) -> bool,
) -> KeyOrders {
    key_orders_with(entries, fields, eligible, &FxHashSet::default())
}

/// [`key_orders_with`] the program's classes whose objects carry their own order: the ones the
/// check found ([`find_ordered_classes`]), or found now.
pub(crate) fn key_orders_in(
    cx: &crate::ctx::Ctx,
    entries: &[(DefId, Vec<u32>)],
    fields: impl Fn(DefId) -> usize,
    eligible: impl Fn(DefId) -> bool,
) -> KeyOrders {
    let carriers = cx.ordered_classes.clone();
    let carriers = carriers.unwrap_or_else(|| find_ordered_classes(cx));
    key_orders_with(entries, fields, eligible, &carriers)
}

/// [`key_orders`], with the classes whose objects carry their own order (`carriers`, the
/// classes of [`ordered_class_roots`]' hierarchies): per-object, and so is a spread's result
/// with one of them as a source.
pub fn key_orders_with(
    entries: &[(DefId, Vec<u32>)],
    fields: impl Fn(DefId) -> usize,
    eligible: impl Fn(DefId) -> bool,
    carriers: &FxHashSet<DefId>,
) -> KeyOrders {
    let mut sites: FxHashMap<DefId, Vec<&[u32]>> = FxHashMap::default();
    let mut plans: FxHashMap<DefId, Vec<&[u32]>> = FxHashMap::default();
    for (d, order) in entries {
        match order.first() {
            Some(&SPREAD_PLAN) => plans.entry(*d).or_default().push(&order[1..]),
            _ => sites.entry(*d).or_default().push(order),
        }
    }
    let mut out = KeyOrders {
        per_object: carriers.clone(),
        ..KeyOrders::default()
    };
    if sites.is_empty() && plans.is_empty() {
        return out;
    }
    // What `merge` gives type `d`.
    let settle = |out: &mut KeyOrders, d: DefId, merge: Merge| {
        out.orders.remove(&d);
        match merge {
            Merge::Order(order) => {
                out.orders.insert(d, order);
            }
            Merge::Varies if fields(d) <= MAX_PER_OBJECT_KEYS && eligible(d) => {
                out.per_object.insert(d);
            }
            Merge::Varies | Merge::Declared => {}
        }
    };
    for (d, written) in &sites {
        settle(&mut out, *d, merged(fields(*d), written));
    }
    // A spread's result lists its keys in the order the spread adds them (`plan_order`): its
    // sources' orders, which may come from other spreads, so again until nothing changes. A
    // result with a source whose objects carry their own order carries its own too.
    let mut results: Vec<DefId> = plans.keys().copied().collect();
    results.sort_unstable();
    let mut settled = false;
    for _ in 0..=results.len() {
        let mut changed = false;
        for &r in &results {
            if out.per_object(r) {
                continue;
            }
            let n = fields(r);
            let rp = &plans[&r];
            let from_own = rp
                .iter()
                .any(|p| plan_sources(p).any(|s| out.per_object(s)));
            let merge = match from_own {
                true => Merge::Varies,
                false => {
                    let expanded: Vec<Vec<u32>> = rp
                        .iter()
                        .map(|p| plan_order(n, p, &out.orders, &fields))
                        .collect();
                    let mut written: Vec<&[u32]> = expanded.iter().map(Vec::as_slice).collect();
                    written.extend(sites.get(&r).into_iter().flatten().copied());
                    merged(n, &written)
                }
            };
            let before = (out.orders.get(&r).cloned(), out.per_object(r));
            settle(&mut out, r, merge);
            changed |= before != (out.orders.get(&r).cloned(), out.per_object(r));
        }
        if !changed {
            settled = true;
            break;
        }
    }
    // Orders still changing after a round per result (spreads whose results copy each other):
    // each object carries its own, right whatever the order would have settled at.
    if !settled {
        for &r in &results {
            settle(&mut out, r, Merge::Varies);
        }
    }
    out
}

/// The first element of a spread's entry in `hir::Program::key_orders` (and, after the result
/// type, in `hir::Program::literal_orders`, where lowering builds a per-object result's word):
/// the keys the spread literal adds, in order, each a field index of the result, or
/// [`PLAN_SOURCE`], a source type, the source's variable (its index in the literal's
/// `hir::spread_lit::SpreadLit::sources`; [`NO_LOCAL`] when it is not one), the
/// number of steps from it to the source and that many pairs, each `(type, field index)` (`h.p`:
/// one) or `(STEP_INDEX, index variable)`, a count and that many `(index in the result, index in the source)` pairs: a source's
/// keys, added in the order its object lists them.
pub const SPREAD_PLAN: u32 = u32::MAX - 2;

/// A source in a [`SPREAD_PLAN`].
pub const PLAN_SOURCE: u32 = u32::MAX - 3;

/// The start of a source that may be a proxy in a [`SPREAD_PLAN`]: the variable that says
/// whether it is one and the variable holding the order its entries come in, a key order word of
/// key numbers (each an index in `SpreadLit::sources`), the number of following parts (the source
/// as it is otherwise), a count and that many indices in the result, one per key number
/// (`u32::MAX`: not in it). One variable twice is a source that says both (`crate::spread_sources`).
pub const PLAN_PROXY: u32 = u32::MAX - 4;

/// The name of the temporary a spread literal is built in when fields are set after it
/// (`{ ...a, ...b }` with an optional field): lowering leaves the key order word of its writes
/// alone, as the word the literal got from its plan already places those keys.
pub const SPREAD_RESULT: &str = "<spread result>";

/// The name of the variable that holds a spread's source for the plan alone, where a later part of
/// the literal may replace it (`body/expr/held_order.rs`).
pub const HELD_SOURCE: &str = "<held source>";

/// A step of a [`PLAN_SOURCE`]'s path: an element of an array, at the index in a variable
/// (`(STEP_INDEX, index in SpreadLit::sources)`).
pub const STEP_INDEX: u32 = u32::MAX;

/// A step of a [`PLAN_SOURCE`]'s path: the object an option holds (`(STEP_SOME, 0)`). The source
/// gives its keys only while the option holds one (`{ ...o }` with `o: T | undefined`).
pub const STEP_SOME: u32 = u32::MAX - 1;

/// A [`PLAN_SOURCE`] whose source is not a variable of the literal's function.
pub const NO_LOCAL: u32 = u32::MAX;

/// The parts of a spread plan (after [`SPREAD_PLAN`]): a key, or a source with its pairs.
#[derive(Clone, Copy)]
pub enum PlanPart<'p> {
    Key(u32),
    Source {
        def: DefId,
        /// The variable the source is or is read from, as an index in the literal's
        /// `SpreadLit::sources` ([`NO_LOCAL`] when none).
        local: u32,
        /// The fields read from `local` to the source, each `(type, field index)`.
        path: &'p [[u32; 2]],
        /// `(index in the result, index in the source)`.
        pairs: &'p [[u32; 2]],
    },
    /// A source that may be a proxy ([`PLAN_PROXY`]).
    Proxy {
        proxy: u32,
        word: u32,
        /// How many of the parts after this one are the source's when it is no proxy.
        parts: usize,
        indices: &'p [u32],
    },
}

/// The parts of `plan` (after [`SPREAD_PLAN`]); a malformed rest ends them.
pub fn plan_parts(mut plan: &[u32]) -> impl Iterator<Item = PlanPart<'_>> {
    std::iter::from_fn(move || match plan {
        [] => None,
        [m, source, local, steps, rest @ ..] if *m == PLAN_SOURCE => {
            let s = 2 * *steps as usize;
            let [count, rest @ ..] = rest.get(s..)? else {
                return None;
            };
            let (path, _) = plan[4..4 + s].as_chunks::<2>();
            let n = (*count as usize).min(rest.len() / 2);
            let (pairs, _) = rest[..2 * n].as_chunks::<2>();
            plan = &rest[2 * n..];
            let (def, local) = (DefId(*source), *local);
            Some(PlanPart::Source {
                def,
                local,
                path,
                pairs,
            })
        }
        [m, proxy, word, parts, count, rest @ ..] if *m == PLAN_PROXY => {
            let (indices, rest) = rest.split_at((*count as usize).min(rest.len()));
            plan = rest;
            Some(PlanPart::Proxy {
                proxy: *proxy,
                word: *word,
                parts: *parts as usize,
                indices,
            })
        }
        [m, ..] if *m == PLAN_SOURCE || *m == PLAN_PROXY => None,
        [i, rest @ ..] => {
            plan = rest;
            Some(PlanPart::Key(*i))
        }
    })
}

/// The source types of `plan`.
pub(crate) fn plan_sources(plan: &[u32]) -> impl Iterator<Item = DefId> + '_ {
    plan_parts(plan).filter_map(|p| match p {
        PlanPart::Source { def, .. } => Some(def),
        PlanPart::Key(_) | PlanPart::Proxy { .. } => None,
    })
}

/// The order of the `n` keys of a spread's result (`plan`), its sources listing theirs in their
/// type's order (`orders`, else the declaration's): each key where the spread adds it first (a
/// key added again keeps its place, as in JavaScript), the keys it never adds last in
/// declaration order.
fn plan_order(
    n: usize,
    plan: &[u32],
    orders: &FxHashMap<DefId, Vec<u32>>,
    fields: &impl Fn(DefId) -> usize,
) -> Vec<u32> {
    let mut placed = vec![false; n];
    let mut out = Vec::with_capacity(n);
    let mut put = |i: u32, out: &mut Vec<u32>| {
        if (i as usize) < n && !placed[i as usize] {
            placed[i as usize] = true;
            out.push(i);
        }
    };
    for part in plan_parts(plan) {
        match part {
            PlanPart::Key(i) => put(i, &mut out),
            // Its objects each carry their own order (`note_spread_plan`).
            PlanPart::Proxy { .. } => {}
            PlanPart::Source { def: d, pairs, .. } => {
                let declared: Vec<u32> = (0..fields(d) as u32).collect();
                for j in orders.get(&d).unwrap_or(&declared) {
                    for p in pairs.iter().filter(|p| p[1] == *j) {
                        put(p[0], &mut out);
                    }
                }
            }
        }
    }
    for i in 0..n as u32 {
        put(i, &mut out);
    }
    out
}

/// What the orders of a type's literals and writes ([`merged`]) give.
#[derive(Debug, PartialEq, Eq)]
enum Merge {
    /// One order for every object, not the declaration's.
    Order(Vec<u32>),
    /// The declaration order.
    Declared,
    /// An order of each object's own: literals that disagree, or an optional field assigned.
    Varies,
}

/// The order of `n` fields that every one of `written` (field indices in a literal's order)
/// keeps, the declaration order breaking ties, and the fields none of them writes last
/// ([`Merge::Order`]). [`Merge::Declared`] when that keeps the declaration order of the written
/// fields; [`Merge::Varies`] when they disagree or an optional field is assigned.
fn merged(n: usize, written: &[&[u32]]) -> Merge {
    let marker = |o: &&[u32]| *o == OPTIONAL_WRITE.as_slice() || *o == PARSED.as_slice();
    let assigned = written.iter().any(marker);
    // `before[j]`: how many fields must come before field `j`; `after[i]`: those after `i`.
    let mut before = vec![0u32; n];
    let mut after: Vec<Vec<u32>> = vec![vec![]; n];
    for order in written.iter().filter(|o| !marker(o)) {
        if order.iter().any(|&i| i as usize >= n) {
            return Merge::Declared;
        }
        for pair in order.windows(2) {
            let (i, j) = (pair[0], pair[1]);
            if !after[i as usize].contains(&j) {
                after[i as usize].push(j);
                before[j as usize] += 1;
            }
        }
    }
    // The lowest declaration index among the fields nothing must precede, each time.
    let mut ready: std::collections::BTreeSet<u32> =
        (0..n as u32).filter(|&i| before[i as usize] == 0).collect();
    let mut out = Vec::with_capacity(n);
    while let Some(i) = ready.pop_first() {
        out.push(i);
        for &j in &after[i as usize] {
            before[j as usize] -= 1;
            if before[j as usize] == 0 {
                ready.insert(j);
            }
        }
    }
    // Fewer than `n`: a cycle, literals that disagree.
    if out.len() != n || assigned {
        return Merge::Varies;
    }
    if out.iter().enumerate().all(|(k, &i)| k as u32 == i) {
        return Merge::Declared;
    }
    // A field no literal writes is added later (an assignment, a parse): last, as JavaScript
    // adds it.
    let mut seen = vec![false; n];
    for &i in written.iter().filter(|o| !marker(o)).flat_map(|o| o.iter()) {
        seen[i as usize] = true;
    }
    let (mut order, later): (Vec<u32>, Vec<u32>) = out.into_iter().partition(|&i| seen[i as usize]);
    order.extend(later);
    Merge::Order(order)
}

#[cfg(test)]
mod tests {
    use super::{key_orders, merged, Merge, NO_LOCAL, OPTIONAL_WRITE, PARSED, PLAN_SOURCE};
    use super::{plan_parts, PlanPart, PLAN_PROXY, SPREAD_PLAN};
    use crate::hir::DefId;

    #[test]
    fn literals_that_agree_give_their_order() {
        let order = |v: &[u32]| Merge::Order(v.to_vec());
        assert_eq!(merged(2, &[&[1, 0]]), order(&[1, 0]));
        assert_eq!(merged(3, &[&[2, 0], &[0, 1]]), order(&[2, 0, 1]));
        // A field no literal writes comes last, once the written ones are out of declaration
        // order; while they keep it, so does the type.
        assert_eq!(merged(3, &[&[2, 1]]), order(&[2, 1, 0]));
        assert_eq!(merged(3, &[&[2, 0]]), order(&[2, 0, 1]));
        assert_eq!(merged(3, &[&[0, 2]]), Merge::Declared);
        // A literal that writes one key only agrees with any order.
        assert_eq!(merged(2, &[&[1, 0], &[0]]), order(&[1, 0]));
    }

    #[test]
    fn the_declaration_order_gives_declared() {
        assert_eq!(merged(2, &[&[0, 1]]), Merge::Declared);
        assert_eq!(merged(3, &[&[0, 1], &[1, 2]]), Merge::Declared);
    }

    #[test]
    fn disagreement_and_assigned_optional_fields_vary() {
        assert_eq!(merged(2, &[&[0, 1], &[1, 0]]), Merge::Varies);
        assert_eq!(merged(3, &[&[1, 0], &[0, 2], &[2, 1]]), Merge::Varies);
        assert_eq!(merged(2, &[&OPTIONAL_WRITE]), Merge::Varies);
        assert_eq!(merged(2, &[&[1, 0], &OPTIONAL_WRITE]), Merge::Varies);
        assert_eq!(merged(2, &[&[0, 1], &OPTIONAL_WRITE]), Merge::Varies);
    }

    #[test]
    fn a_parsed_type_varies() {
        assert_eq!(merged(2, &[&PARSED]), Merge::Varies);
        assert_eq!(merged(3, &[&[1, 0], &PARSED]), Merge::Varies);
        assert_eq!(
            merged(2, &[&[0, 1], &PARSED, &OPTIONAL_WRITE]),
            Merge::Varies
        );
    }

    /// A plan: `SPREAD_PLAN`, then the parts.
    fn plan(parts: &[u32]) -> Vec<u32> {
        [&[SPREAD_PLAN], parts].concat()
    }

    #[test]
    fn plan_parts_reads_keys_and_sources() {
        let show = |p: &[u32]| -> Vec<String> {
            plan_parts(p)
                .map(|part| match part {
                    PlanPart::Key(i) => format!("k{i}"),
                    PlanPart::Proxy {
                        proxy,
                        word,
                        parts,
                        indices,
                    } => format!("p{proxy},{word}+{parts}:{indices:?}"),
                    PlanPart::Source {
                        def,
                        local,
                        path,
                        pairs,
                    } => {
                        format!("s{}@{local}{path:?}:{pairs:?}", def.0)
                    }
                })
                .collect()
        };
        let p = [1, PLAN_SOURCE, 7, 3, 0, 2, 0, 1, 1, 0, 0];
        assert_eq!(show(&p), ["k1", "s7@3[]:[[0, 1], [1, 0]]", "k0"]);
        // A source read through a field of a variable (`h.p`, field 2 of type 5).
        let p = [PLAN_SOURCE, 7, 3, 1, 5, 2, 1, 1, 0, 0];
        assert_eq!(show(&p), ["s7@3[[5, 2]]:[[1, 0]]", "k0"]);
        // A source that may be a proxy, its one part after it.
        let p = [PLAN_PROXY, 4, 5, 1, 2, 1, 0, PLAN_SOURCE, 7, 3, 0, 1, 0, 0];
        assert_eq!(show(&p), ["p4,5+1:[1, 0]", "s7@3[]:[[0, 0]]"]);
        assert_eq!(show(&[0, PLAN_PROXY, 4, 5]), ["k0"]);
        // A source cut short ends the parts.
        assert_eq!(show(&[0, PLAN_SOURCE, 7]), ["k0"]);
        assert_eq!(show(&[0, PLAN_SOURCE, 7, 3, 2, 5]), ["k0"]);
    }

    #[test]
    fn a_spread_result_follows_its_source_order() {
        // Type 1 (fields a, b) is written `b, a`; type 2 copies it with `{ ...x }` (pairs
        // `(result, source)`): its keys come in the source's order.
        let (src, res) = (DefId(1), DefId(2));
        let copy = plan(&[PLAN_SOURCE, 1, NO_LOCAL, 0, 2, 0, 0, 1, 1]);
        let entries = vec![(src, vec![1, 0]), (res, copy.clone())];
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert_eq!(ko.of(res), Some(&[1, 0][..]));
        assert!(!ko.per_object(res));
        // A key written before the spread goes first: `{ b: 1, ...x }` with x's `a, b`.
        let first = plan(&[1, PLAN_SOURCE, 1, NO_LOCAL, 0, 2, 0, 0, 1, 1]);
        let entries = vec![(res, first)];
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert_eq!(ko.of(res), Some(&[1, 0][..]));
        // A source whose objects each carry their own order makes the result's each its own.
        let entries = vec![(src, vec![1, 0]), (src, vec![0, 1]), (res, copy)];
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert!(ko.per_object(src) && ko.per_object(res));
        assert_eq!(ko.of(res), None);
    }

    #[test]
    fn spread_results_settle_through_chains() {
        // 3 copies 2, which copies 1 (written `b, a`): the order reaches 3 whatever the order
        // the results are visited in.
        let copy = |from: u32| plan(&[PLAN_SOURCE, from, NO_LOCAL, 0, 2, 0, 0, 1, 1]);
        let entries = vec![
            (DefId(3), copy(2)),
            (DefId(2), copy(1)),
            (DefId(1), vec![1, 0]),
        ];
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert_eq!(ko.of(DefId(3)), Some(&[1, 0][..]));
        // A result that disagrees with its type's own literal varies.
        let entries = vec![
            (DefId(1), vec![1, 0]),
            (DefId(2), copy(1)),
            (DefId(2), vec![0, 1]),
        ];
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert!(ko.per_object(DefId(2)));
    }

    #[test]
    fn spread_results_that_copy_each_other_settle() {
        // 1 is built from `{ ...b }` of 2 and 2 from `{ ...a }` of 1: with no other literal both
        // keep the declaration order; with a literal of 1 writing `b, a` every object lists
        // `b, a` (each type orders so, or carries its own order, which the literal and the
        // copies set so); a literal of 2 writing `a, b` against it makes both each object's own.
        let copy = |from: u32| plan(&[PLAN_SOURCE, from, NO_LOCAL, 0, 2, 0, 0, 1, 1]);
        let cycle = vec![(DefId(1), copy(2)), (DefId(2), copy(1))];
        let ko = key_orders(&cycle, |_| 2, |_| true);
        assert_eq!((ko.of(DefId(1)), ko.of(DefId(2))), (None, None));
        assert!(!ko.per_object(DefId(1)) && !ko.per_object(DefId(2)));
        let mut entries = cycle.clone();
        entries.push((DefId(1), vec![1, 0]));
        let ko = key_orders(&entries, |_| 2, |_| true);
        for d in [DefId(1), DefId(2)] {
            assert!(ko.per_object(d) || ko.of(d) == Some(&[1, 0][..]));
        }
        entries.push((DefId(2), vec![0, 1]));
        let ko = key_orders(&entries, |_| 2, |_| true);
        assert!(ko.per_object(DefId(1)) && ko.per_object(DefId(2)));
    }
}
