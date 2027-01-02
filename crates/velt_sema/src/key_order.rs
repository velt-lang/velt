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
//! a write through `any` counts for the types it may reach (`crate::key_order_writes`);
//! sema notes each such assignment as an [`OPTIONAL_WRITE`] entry). Such a type is
//! **per-object** ([`KeyOrders::per_object`]): each object carries its own order in a hidden word
//! lowering adds to its layout. A type that cannot carry one ([`key_orders`]' `eligible`, or more
//! than [`MAX_PER_OBJECT_KEYS`] keys) keeps its declaration order. A type `JSON.parse<T>` reads
//! is per-object too ([`PARSED`]): its objects list their keys in the order of the text. So is, in a
//! program that builds objects from records in generic bodies (`{} as Pick<T, K>` filled by
//! `r[k] = o[k]`), a type whose literals agree on an order other than its declaration's: such an object
//! lists its keys in the order they were set ([`note_filled`]).
//!
//! A spread literal (`{ ...a, k: v }`) adds its keys in the order of its plan ([`SPREAD_PLAN`]):
//! each source's keys in the order its object lists them, a key written in its place, a key
//! added again keeping its first place. Its type takes the order the plan gives from its
//! sources' orders (merged with its other literals'), or is per-object when a source's type is;
//! lowering then builds each such object's word from its sources' words at run time.

pub use crate::extra_keys::claimable;
use crate::hir::DefId;
use rustc_hash::{FxHashMap, FxHashSet};

mod plan;
pub(crate) use plan::plan_sources;
pub use plan::{
    order_types, plan_parts, plan_types, PlanPart, HELD_SOURCE, KEPT_SOURCE, NO_LOCAL, ONLY_SOURCE,
    PLAN_PROXY, PLAN_SOURCE, SPREAD_PLAN, SPREAD_RESULT, STEP_INDEX, STEP_SOME,
};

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

    /// Every type with an order other than its declaration's ([`Self::of`]).
    pub(crate) fn orders(&self) -> impl Iterator<Item = (DefId, &[u32])> {
        self.orders.iter().map(|(d, o)| (*d, o.as_slice()))
    }

    /// The types whose objects each have their own ([`Self::per_object`]).
    pub(crate) fn each_its_own(&self) -> impl Iterator<Item = DefId> + '_ {
        self.per_object.iter().copied()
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
    classes_of_ordered_roots(
        &cx.classes_asked(crate::units::asked::Question::Pass),
        class,
    )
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

/// In a program that fills objects from records (`hir::Program::record_fills`), notes the types whose
/// literals agree on an order other than the declaration's as per-object (module docs). Which types are
/// filled is known only once the program is lowered. One whose literals write its keys as they are declared
/// keeps that order: a fill that sets them in another stops the program (velt_vir any_record.rs), as an
/// order in each of its objects would cost every such type its listing code.
pub(crate) fn note_filled(cx: &mut crate::ctx::Ctx, instances: &[(DefId, Vec<crate::hir::TyId>)]) {
    if !cx.objects.record_fills {
        return;
    }
    let fields = |d: DefId| cx.adt(d).map_or(0, |a| a.fields.len());
    let orders = key_orders_in(cx, &cx.key_orders, fields, |d| may_carry_order_in(cx, d));
    let listed = orders.orders().map(|(d, _)| d);
    let mut filled: Vec<DefId> = listed
        .filter(|&d| !cx.declared_in_std(d) && may_carry_order_in(cx, d))
        .filter(|&d| fields(d) <= MAX_PER_OBJECT_KEYS)
        .collect();
    if filled.is_empty() {
        return;
    }
    let observed = crate::key_order_seen::observed(cx, instances);
    filled.retain(|d| observed.contains(*d));
    filled.sort_unstable();
    (cx.key_orders).extend(filled.into_iter().map(|d| (d, OPTIONAL_WRITE.to_vec())));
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
    // (Std's unit saves what its own code parses; `instances` has all that this check reaches.)
    cx.object_impls.views.parsed = false;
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
        cx.object_impls.views.parsed |= cx.dynamic(t).is_some();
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

/// The orders of the finished program `hir`, whose literals write their keys as `entries` say.
pub(crate) fn of_program(hir: &crate::hir::Program, entries: &[(DefId, Vec<u32>)]) -> KeyOrders {
    let adt = |d: DefId| match hir.def(d) {
        crate::hir::Def::Adt(a) => Some(a),
        _ => None,
    };
    key_orders_with(
        entries,
        |d| adt(d).map_or(0, |a| a.fields.len()),
        |d| adt(d).is_some_and(may_carry_order),
        &ordered_classes(hir),
    )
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
mod tests;
