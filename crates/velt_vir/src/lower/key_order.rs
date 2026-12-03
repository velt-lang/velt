//! The order a struct or object type's keys are listed in (`Object.keys`, `for...in`,
//! `console.log`; #1593). JavaScript lists an object's string keys in the order they were added;
//! a literal adds them in the order it writes them. Sema notes that order for every literal of
//! such a type (`hir::Program::key_orders`); here the orders of all the program's literals, std's
//! among them, are merged into one per type, the order every literal agrees with (a key no
//! literal writes keeps its declaration position among the others).
//!
//! A type keeps its declaration order (no entry, the code main builds) when:
//! - its literals disagree (one writes `a, b`, another `b, a`): the order depends on the object;
//! - a literal spreads into it: the keys a spread adds come in its source's order;
//! - code assigns one of its optional fields (`b.p = 2`, a `delete`): an absent key that becomes
//!   present goes last, so the order depends on what ran.
//!
//! Those are left for a per-object order (#1593's second part).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId, TyKind};

/// The types whose keys are listed in an order other than their declaration's: the field
/// indices in that order.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct KeyOrders {
    orders: FxHashMap<DefId, Vec<u32>>,
}

impl KeyOrders {
    /// The field indices of `d` in the order its keys are listed, when that is not their
    /// declaration order.
    pub(super) fn of(&self, d: DefId) -> Option<&[u32]> {
        self.orders.get(&d).map(Vec::as_slice)
    }
}

/// The key orders of the program's types (module docs): one walk over every body, once.
pub(super) fn key_orders(hir: &hir::Program) -> KeyOrders {
    let mut sites: FxHashMap<DefId, Vec<&[u32]>> = FxHashMap::default();
    let mut spreads: Vec<(DefId, &[u32])> = vec![];
    for (d, order) in &hir.key_orders {
        match order.first() {
            Some(&SPREAD_SOURCE) => spreads.push((*d, &order[1..])),
            _ => sites.entry(*d).or_default().push(order),
        }
    }
    if sites.is_empty() && spreads.is_empty() {
        return KeyOrders::default();
    }
    let wanted: FxHashSet<DefId> = (sites.keys().copied())
        .chain(spreads.iter().map(|(r, _)| *r))
        .collect();
    let assigned = optional_writes(hir, &wanted);
    let fields = |d: DefId| match hir.def(d) {
        hir::Def::Adt(a) => a.fields.len(),
        _ => 0,
    };
    let mut orders = FxHashMap::default();
    for (d, written) in &sites {
        if !assigned.contains(d) {
            if let Some(order) = merged(fields(*d), written) {
                orders.insert(*d, order);
            }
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
        if assigned.contains(&r) {
            continue;
        }
        let mut written: Vec<&[u32]> = orders_of_r.iter().map(Vec::as_slice).collect();
        written.extend(sites.get(&r).into_iter().flatten().copied());
        match merged(fields(r), &written) {
            Some(order) => orders.insert(r, order),
            None => orders.remove(&r),
        };
    }
    KeyOrders { orders }
}

/// The first element of a spread's entry in `hir::Program::key_orders`.
const SPREAD_SOURCE: u32 = u32::MAX - 1;

/// The order of the `n` keys of a spread's result, `spread` being `[source, (index in the
/// result, index in the source)...]`: the result's declaration order, with the keys taken from
/// the source in the source's order (`orders`, else its declaration order).
fn spread_order(n: usize, spread: &[u32], orders: &FxHashMap<DefId, Vec<u32>>) -> Option<Vec<u32>> {
    let (&source, pairs) = spread.split_first()?;
    let source_order = orders.get(&DefId(source));
    let rank = |j: u32| source_order.map_or(j as usize, |o| o.iter().position(|&i| i == j).unwrap_or(j as usize));
    let mut taken: Vec<(u32, u32)> = pairs.chunks_exact(2).map(|p| (p[0], p[1])).collect();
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

/// The types among `wanted` whose optional fields some code assigns.
fn optional_writes(
    hir: &hir::Program,
    wanted: &FxHashSet<DefId>,
) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    super::module_state::walk_writes(hir, &mut |_, e| {
        let (hir::ExprKind::Assign { place, .. } | hir::ExprKind::CompoundAssign { place, .. }) =
            &e.kind
        else {
            return;
        };
        let mut p = place.as_ref();
        // A narrowed or cast place assigns the field under it.
        while let hir::ExprKind::UnwrapSome(x, _)
        | hir::ExprKind::UnwrapVariant { expr: x, .. }
        | hir::ExprKind::Downcast(x) = &p.kind
        {
            p = x;
        }
        let hir::ExprKind::Field { base, index, .. } = &p.kind else {
            return;
        };
        let TyKind::Adt(d, _) = hir.types.kind(base.ty) else {
            return;
        };
        if !wanted.contains(d) {
            return;
        }
        let hir::Def::Adt(a) = hir.def(*d) else {
            return;
        };
        if (a.fields.get(*index as usize)).is_some_and(|f| f.optional || f.presence) {
            out.insert(*d);
        }
    });
    out
}

/// The order of `n` fields that every one of `written` (field indices in a literal's order)
/// keeps, the declaration order breaking ties; `None` when that is the declaration order, when
/// they disagree, or when one is a spread's (`u32::MAX`).
fn merged(n: usize, written: &[&[u32]]) -> Option<Vec<u32>> {
    // `before[j]`: how many fields must come before field `j`; `after[i]`: those after `i`.
    let mut before = vec![0u32; n];
    let mut after: Vec<Vec<u32>> = vec![vec![]; n];
    for order in written {
        for pair in order.windows(2) {
            let (i, j) = (pair[0], pair[1]);
            if i as usize >= n || j as usize >= n {
                return None;
            }
            if !after[i as usize].contains(&j) {
                after[i as usize].push(j);
                before[j as usize] += 1;
            }
        }
        if order.iter().any(|&i| i as usize >= n) {
            return None;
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
    let declared = out.iter().enumerate().all(|(k, &i)| k as u32 == i);
    // Fewer than `n`: a cycle, literals that disagree.
    (out.len() == n && !declared).then_some(out)
}

impl super::Cx<'_> {
    /// The field indices of `d` in the order its keys are listed, when that is not their
    /// declaration order (module docs).
    pub(super) fn key_order(&mut self, d: DefId) -> Option<Vec<u32>> {
        let hir = self.hir;
        let orders = self.key_orders.get_or_insert_with(|| key_orders(hir));
        orders.of(d).map(<[u32]>::to_vec)
    }
}

#[cfg(test)]
mod tests {
    use super::merged;

    #[test]
    fn literals_that_agree_give_their_order() {
        assert_eq!(merged(2, &[&[1, 0]]), Some(vec![1, 0]));
        assert_eq!(merged(3, &[&[2, 0], &[0, 1]]), Some(vec![2, 0, 1]));
        // A field no literal writes keeps its declaration position among the others.
        assert_eq!(merged(3, &[&[2, 1]]), Some(vec![0, 2, 1]));
        // A literal that writes one key only agrees with any order.
        assert_eq!(merged(2, &[&[1, 0], &[0]]), Some(vec![1, 0]));
    }

    #[test]
    fn the_declaration_order_disagreement_and_spreads_give_none() {
        assert_eq!(merged(2, &[&[0, 1]]), None);
        assert_eq!(merged(2, &[&[0, 1], &[1, 0]]), None);
        assert_eq!(merged(3, &[&[1, 0], &[0, 2], &[2, 1]]), None);
        assert_eq!(merged(2, &[&[u32::MAX]]), None);
        assert_eq!(merged(2, &[&[1, 0], &[u32::MAX]]), None);
    }
}
