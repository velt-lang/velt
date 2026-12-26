//! What undoing a check drops (recheck.rs).

use super::*;

fn lens(completed: usize) -> Lens {
    Lens {
        diags: 0,
        throw_checks: 0,
        value_stores: 0,
        thread_local_uses: 0,
        fresh_checks: 0,
        fn_hiding: 0,
        whole_into: 0,
        object_copies: [0; 10],
        fn_values: 0,
        part_sites: 0,
        write_sites: 0,
        setterless: 0,
        fn_defs: 0,
        closures: 0,
        reported: 0,
        completed,
        globals_done: 0,
        once_done: 0,
        kept: 0,
        class_values: 0,
        defs: 0,
        ide: None,
    }
}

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

/// A body checked after a mark inside the body (`Mark::here`) that checks nothing else ends
/// with as many completed bodies as the mark saw: its rollback still drops its part, and
/// keeps the one recorded before the mark.
#[test]
fn rollback_drops_the_parts_after_a_mark_inside_a_body() {
    let body = |at: usize| Part::new(lens(at), lens(at), PartOf::Body, false);
    let mut frame = Frame::default();
    frame.parts.push(body(0));
    // Mark::here: one part so far, one completed body (the first one's).
    let at = frame.parts.len();
    // A body checked during the try: its part ends before it is completed.
    frame.parts.push(body(1));
    frame.truncate_parts(at);
    assert_eq!(frame.parts.len(), 1);
    assert_eq!(frame.parts[0].whole_end().completed, 1);
}

/// What is made once holds the bodies checked for it: the outermost parts are a body, and
/// one made thing with the body inside it, each with the bodies' own entries.
#[test]
fn a_part_inside_another_is_not_an_outermost_one() {
    let body = |s: usize, e: usize| Part::new(lens(s), lens(e), PartOf::Body, false);
    let once = Part::new(lens(1), lens(3), PartOf::Once(1), false);
    let parts = [body(0, 0), body(1, 2), once];
    let found: Vec<(usize, usize)> = (outermost(&parts).iter())
        .map(|(s, e)| (s.completed, e.completed))
        .collect();
    assert_eq!(found, [(0, 1), (1, 3)]);
    // With what lay between them gone, a later one moves down.
    let keep = [(lens(2), lens(4))];
    assert_eq!(lens(3).moved(&lens(1), &keep).completed, 2);
    assert_eq!(lens(4).moved(&lens(1), &keep).completed, 3);
}
