//! Tests of the merged key orders (`super`) and the spread plans.

use super::{key_orders, merged, Merge, NO_LOCAL, OPTIONAL_WRITE, PARSED, PLAN_SOURCE};
use super::{order_types, plan_parts, plan_types, PlanPart, PLAN_PROXY, SPREAD_PLAN};
use super::{STEP_INDEX, STEP_SOME};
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

/// Where a plan names types, among numbers that may read the same.
#[test]
fn a_plan_says_where_its_types_are() {
    let p = [
        7,
        PLAN_PROXY,
        7,
        5,
        1,
        2,
        7,
        7,
        PLAN_SOURCE,
        7,
        7,
        4,
        7,
        7,
        STEP_SOME,
        0,
        STEP_INDEX,
        7,
        9,
        7,
        1,
        7,
        7,
        7,
    ];
    assert_eq!(plan_types(&p), [9, 12, 18]);
    assert_eq!(order_types(&plan(&p)), [10, 13, 19]);
    assert!(order_types(&p).is_empty());
    assert!(plan_types(&[PLAN_SOURCE, 7, 7, 1, 7]).is_empty());
}
