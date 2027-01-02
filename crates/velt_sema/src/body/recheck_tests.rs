//! What undoing a check drops (recheck.rs).

use super::*;

#[test]
fn a_closure_name_gives_its_function_and_number() {
    assert_eq!(closure_number("main::{closure#0}"), Some(("main", 0)));
    assert_eq!(
        closure_number("std/lang/hooks/class_object::classObject::{closure#12}"),
        Some(("std/lang/hooks/class_object::classObject", 12))
    );
    assert_eq!(
        closure_number("f::{closure#1}::{closure#3}"),
        Some(("f::{closure#1}", 3))
    );
    assert_eq!(closure_number("main"), None);
    assert_eq!(closure_number("f::{closure#x}"), None);
}

/// Notes with the closures `ids`.
fn closures(ids: &[u32], diags: Vec<Diagnostic>) -> Noted {
    Noted::of(Lists {
        diags,
        closures: ids.iter().map(|&i| DefId(i)).collect(),
        ..Lists::default()
    })
}

/// How long the lists are when `n` closures were noted.
fn at(n: u32) -> Lens {
    Lens {
        closures: n,
        ..Lens::default()
    }
}

fn node(d: u32, from: u32, own: &[u32], children: Vec<Node>) -> Node {
    Node {
        of: Of::Body(DefId(d), Checked::default()),
        id: d,
        at: at(from),
        defs: (0, 0),
        views: 0,
        open: false,
        noted: closures(own, vec![]),
        children,
    }
}

/// `1` notes 10, checks `2` (which notes 20, checks `3` and notes 21), notes 11, checks `4` and
/// notes 12.
fn nested() -> Node {
    let three = node(3, 1, &[30, 31], vec![]);
    let two = node(2, 1, &[20, 21], vec![three]);
    node(1, 0, &[10, 11, 12], vec![two, node(4, 2, &[40], vec![])])
}

/// What was noted meanwhile lies where it was checked, and each body's own is the rest.
#[test]
fn the_places_of_nested_bodies_are_those_they_were_checked_at() {
    // 10 [20 [30 31] 21] 11 [40] 12, from 5 on.
    let mut found = vec![];
    nested().places(at(5), &mut |n, start, end| {
        let Of::Body(d, _) = n.of else { return };
        found.push((d.0, start.closures, end.closures));
    });
    assert_eq!(found, [(3, 7, 9), (2, 6, 10), (4, 11, 12), (1, 5, 13)]);
    assert_eq!(nested().len(), at(8));
}

/// Each diagnostic is written out where the closures noted beside it would be.
#[test]
fn a_diagnostic_moves_where_it_is_written_out() {
    fn said(n: &mut Node) {
        let text = |d: &DefId| Diagnostic::error(format!("{}", d.0), velt_common::Span::DUMMY);
        let own = n.noted.closures().to_vec();
        let ids: Vec<u32> = own.iter().map(|d| d.0).collect();
        n.noted = closures(&ids, own.iter().map(text).collect());
        n.at.diags = n.at.closures;
        n.children.iter_mut().for_each(said);
    }
    let mut n = nested();
    said(&mut n);
    let mut found = vec![];
    let end = n.written_diags(5, &mut |at, to, d| found.push((at, to, d.message.clone())));
    assert_eq!(end, 13);
    let texts: Vec<&str> = found.iter().map(|x| x.2.as_str()).collect();
    assert_eq!(texts, ["10", "20", "30", "31", "21", "11", "40", "12"]);
    assert!(found.iter().enumerate().all(|(i, x)| x.1 == 5 + i));
    assert_eq!(found[4].0, (2, 1));
}

/// Where the list a check stands in was cut, it stands at the cut.
#[test]
fn a_kept_check_stands_where_its_list_was_cut() {
    assert_eq!(at(7).cut(at(3)), at(3));
    assert_eq!(at(2).cut(at(3)), at(2));
}

fn write(cx: &mut Ctx, site: u32) {
    let span = velt_common::Span {
        lo: site,
        hi: site + 1,
        ..velt_common::Span::DUMMY
    };
    cx.object_copies.record_writes.push((cx.ty.str_, span));
}

/// A cast trial drops a write before the next mark. A second trial reaches
/// the same length and keeps a child when it rolls back to that mark.
fn trials(cx: &mut Ctx, own: bool) {
    enter(cx);
    write(cx, 1);
    let before = cx.object_copies.mark();
    write(cx, 2);
    made_once(cx, |cx| write(cx, 3));
    cx.object_copies.rollback(before);
    let mark = Mark::here(cx);
    write(cx, 4);
    made_once(cx, |cx| write(cx, 5));
    if own {
        mark.rollback_own(cx);
    } else {
        mark.rollback_keeping_bodies(cx);
    }
}

#[test]
fn an_earlier_child_cannot_stand_past_one_kept_at_the_mark() {
    let mut cx = Ctx::new(&[], 0);
    trials(&mut cx, false);
    let sites: Vec<_> = children(&cx).iter().map(|n| n.at.record_writes).collect();
    assert_eq!(sites, [1, 1]);
}

#[test]
fn a_write_by_a_kept_child_survives_before_the_next_parent_write() {
    let mut cx = Ctx::new(&[], 0);
    trials(&mut cx, true);
    write(&mut cx, 6);
    leave(&mut cx, Of::Once);
    let sites: Vec<_> = cx
        .object_copies
        .record_writes
        .iter()
        .map(|(_, span)| span.lo)
        .collect();
    assert_eq!(sites, [1, 3, 5, 6]);
}
