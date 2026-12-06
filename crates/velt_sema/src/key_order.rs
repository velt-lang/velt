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
//! sema notes each such assignment as an [`OPTIONAL_WRITE`] entry). Such a type is
//! **per-object** ([`KeyOrders::per_object`]): each object carries its own order in a hidden word
//! lowering adds to its layout. A type that cannot carry one ([`key_orders`]' `eligible`, or more
//! than [`MAX_PER_OBJECT_KEYS`] keys) keeps its declaration order, as does a type a spread fills
//! ([`SPREAD_FILL`]: the keys a spread adds come in its source's order). A type `JSON.parse<T>`
//! reads is per-object too ([`PARSED`]): its objects list their keys in the order of the text.

use crate::hir::DefId;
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

/// The entry sema notes for a spread into a type (module docs).
pub const SPREAD_FILL: [u32; 2] = [u32::MAX, u32::MAX];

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

/// [`may_carry_order`] while bodies are checked, before `AdtDef`'s flags are made
/// (`finalize`, which they mirror).
pub(crate) fn may_carry_order_in(cx: &crate::ctx::Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let declared_struct =
        a.kind == crate::hir::AdtKind::Struct && a.decl.is_some() && !cx.place_struct(d);
    let c_struct = a.decl.is_some_and(|t| t.c_struct);
    a.kind != crate::hir::AdtKind::Class && !declared_struct && !c_struct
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
    let mut sites: FxHashMap<DefId, Vec<&[u32]>> = FxHashMap::default();
    let mut spreads: Vec<(DefId, &[u32])> = vec![];
    for (d, order) in entries {
        match order.first() {
            Some(&SPREAD_SOURCE) => spreads.push((*d, &order[1..])),
            _ => sites.entry(*d).or_default().push(order),
        }
    }
    if sites.is_empty() && spreads.is_empty() {
        return KeyOrders::default();
    }
    let (mut orders, mut per_object) = (FxHashMap::default(), FxHashSet::default());
    for (d, written) in &sites {
        let n = fields(*d);
        match merged(n, written) {
            Merge::Order(order) => {
                orders.insert(*d, order);
            }
            Merge::Varies if n <= MAX_PER_OBJECT_KEYS && eligible(*d) => {
                per_object.insert(*d);
            }
            Merge::Varies | Merge::Declared => {}
        }
    }
    // A spread's result lists the keys it took from a source in the source's order.
    let mut derived: FxHashMap<DefId, Vec<Vec<u32>>> = FxHashMap::default();
    for (r, spread) in spreads {
        if let Some(order) = spread_order(fields(r), spread, &orders) {
            derived.entry(r).or_default().push(order);
        }
    }
    for (r, orders_of_r) in derived {
        let mut written: Vec<&[u32]> = orders_of_r.iter().map(Vec::as_slice).collect();
        written.extend(sites.get(&r).into_iter().flatten().copied());
        match merged(fields(r), &written) {
            Merge::Order(order) => orders.insert(r, order),
            _ => orders.remove(&r),
        };
    }
    KeyOrders { orders, per_object }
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

/// The first element of a spread's entry in `hir::Program::key_orders`.
const SPREAD_SOURCE: u32 = u32::MAX - 1;

/// The order of the `n` keys of a spread's result, `spread` being `[source, (index in the
/// result, index in the source)...]`: the result's declaration order, with the keys taken from
/// the source in the source's order (`orders`, else its declaration order).
fn spread_order(n: usize, spread: &[u32], orders: &FxHashMap<DefId, Vec<u32>>) -> Option<Vec<u32>> {
    let (&source, pairs) = spread.split_first()?;
    let source_order = orders.get(&DefId(source));
    let rank = |j: u32| {
        source_order.map_or(j as usize, |o| {
            o.iter().position(|&i| i == j).unwrap_or(j as usize)
        })
    };
    let mut taken: Vec<(u32, u32)> = pairs
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .collect();
    if taken.iter().any(|&(k, _)| k as usize >= n) {
        return None;
    }
    let mut at: Vec<u32> = taken.iter().map(|&(k, _)| k).collect();
    at.sort_unstable();
    taken.sort_by_key(|&(_, j)| rank(j));
    let mut order: Vec<u32> = (0..n as u32).collect();
    for (slot, (k, _)) in at.into_iter().zip(taken) {
        order[slot as usize] = k;
    }
    Some(order)
}

/// The order of `n` fields that every one of `written` (field indices in a literal's order)
/// keeps, the declaration order breaking ties, and the fields none of them writes last
/// ([`Merge::Order`]). [`Merge::Declared`] when that keeps the declaration order of the written
/// fields, or a spread fills the type; [`Merge::Varies`] when they disagree or an optional field
/// is assigned.
fn merged(n: usize, written: &[&[u32]]) -> Merge {
    if written.contains(&SPREAD_FILL.as_slice()) {
        return Merge::Declared;
    }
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
    use super::{merged, Merge, OPTIONAL_WRITE, PARSED, SPREAD_FILL};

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
    fn the_declaration_order_and_spreads_give_declared() {
        assert_eq!(merged(2, &[&[0, 1]]), Merge::Declared);
        assert_eq!(merged(2, &[&[1, 0], &SPREAD_FILL]), Merge::Declared);
        assert_eq!(
            merged(2, &[&[1, 0], &OPTIONAL_WRITE, &SPREAD_FILL]),
            Merge::Declared
        );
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
        // A spread still keeps the declaration order (its keys come in its source's order).
        assert_eq!(merged(2, &[&PARSED, &SPREAD_FILL]), Merge::Declared);
    }
}
