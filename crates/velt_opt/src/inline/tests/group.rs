//! [`run_group`]: inlining one group of the call graph at a time, for a driver that optimizes the
//! program callees' groups first.

use super::*;

/// One round of [`run_group`] per group, in `groups`' order, with the counts taken before.
fn by_groups(p: &mut Program, groups: &[&[FuncId]]) {
    let mut budget = Budget::for_program(p);
    let counts = CallCounts::of(p);
    for members in groups {
        run_group(p, &mut budget, &counts, members, crate::Served::default());
    }
    assert_valid(p);
}

#[test]
fn a_group_inlines_into_its_members_only() {
    let mut pb = ProgramBuilder::new();
    let small = pb.add(adder("small", 20, Linkage::Internal));
    let a = pb.add(caller_named("a", &[small], 1, Linkage::Export));
    let b = pb.add(caller_named("b", &[small], 1, Linkage::Export));
    let mut p = pb.finish();
    by_groups(&mut p, &[&[a]]);
    assert_eq!(calls_to(&p.funcs[a.0 as usize], small), 0);
    assert_eq!(calls_to(&p.funcs[b.0 as usize], small), 1, "not a member");
}

/// `mid`'s callers are groups of their own: whichever goes first, each inlines what it would
/// alone (the called-once rule reads the counts taken before the groups).
#[test]
fn what_a_group_inlines_does_not_depend_on_the_order_of_the_groups() {
    let mut pb = ProgramBuilder::new();
    let mid = pb.add(adder("mid", 500, Linkage::Internal));
    let looping = pb.add(looping_caller_named("looping", &[mid]));
    let plain = pb.add(caller_named("plain", &[mid], 1, Linkage::Export));
    let fresh = pb.finish();
    let mut ahead = fresh.clone();
    by_groups(&mut ahead, &[&[looping], &[plain]]);
    let mut behind = fresh;
    by_groups(&mut behind, &[&[plain], &[looping]]);
    for f in [looping, plain] {
        let (x, y) = (&ahead.funcs[f.0 as usize], &behind.funcs[f.0 as usize]);
        assert_eq!(format!("{x:?}"), format!("{y:?}"), "{}", x.symbol);
    }
    assert_eq!(
        calls_to(&ahead.funcs[looping.0 as usize], mid),
        0,
        "in a loop"
    );
    assert_eq!(
        calls_to(&ahead.funcs[plain.0 as usize], mid),
        1,
        "called twice more"
    );
}

/// A function added after the counts were taken (a pass's clone) is not counted: it is taken as
/// called more than once, and not recursive.
#[test]
fn a_function_added_after_the_counts_counts_as_called_more_than_once() {
    let mut pb = ProgramBuilder::new();
    let a = pb.add(caller_named("a", &[], 1, Linkage::Export));
    let mut p = pb.finish();
    let mut budget = Budget::for_program(&p);
    let counts = CallCounts::of(&p);
    let clone = FuncId(p.funcs.len() as u32);
    p.funcs.push(adder("big$spec0", 500, Linkage::Internal));
    p.funcs[a.0 as usize] = caller_named("a", &[clone], 1, Linkage::Export);
    run_group(&mut p, &mut budget, &counts, &[a], crate::Served::default());
    assert_valid(&p);
    assert_eq!(calls_to(&p.funcs[a.0 as usize], clone), 1);
}
