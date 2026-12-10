//! The called-once rule reads counts that copying bodies does not change (the lowered program's, or
//! the round's start), so what a caller inlines does not depend on the visit order (#2943).

use super::*;

/// `mid` is called twice in `looping`'s loop and once in `plain`, outside any loop. `looping`
/// inlines both its calls (in a loop, up to `LOOP_COST`); `plain`'s call is too big for a call
/// outside a loop and keeps it, whether `looping` came first or not. With the count updated as
/// bodies were copied, `plain` visited after `looping` found `mid` called once and inlined it.
#[test]
fn a_callee_with_more_callers_stays_a_call_whichever_caller_comes_first() {
    for looping_first in [true, false] {
        let mut pb = ProgramBuilder::new();
        let mid = pb.add(adder("mid", 500, Linkage::Internal));
        let looping = looping_caller_named("looping", &[mid]);
        let plain = caller_named("plain", &[mid], 1, Linkage::Export);
        let (first, second) = match looping_first {
            true => (looping, plain),
            false => (plain, looping),
        };
        let first = pb.add(first);
        let second = pb.add(second);
        let mut p = pb.finish();
        inline(&mut p);
        let (looping, plain) = match looping_first {
            true => (first, second),
            false => (second, first),
        };
        let at = |f: FuncId| calls_to(&p.funcs[f.0 as usize], mid);
        assert_eq!(at(looping), 0, "in a loop (looping first: {looping_first})");
        assert_eq!(
            at(plain),
            1,
            "too big outside a loop (looping first: {looping_first})"
        );
    }
}

/// For a library caller the rule reads the lowered program's counts in every round
/// (`budget::Lowered`), as the optimized-VIR cache's keys hold them: `mid`, called by `first` and
/// by `second` (library functions) in the lowered program, stays a call in `first` once `second`
/// no longer calls it (here its call removed, as inlining or `dead_funcs` elsewhere in the
/// program would), where the round's own count found it called once and inlined it free.
#[test]
fn the_called_once_rule_reads_the_lowered_counts() {
    let mut pb = ProgramBuilder::new();
    let mid = pb.add(adder("mid", 500, Linkage::Internal));
    let first = pb.add(caller_named(
        "_V3stdP3libN5first",
        &[mid],
        1,
        Linkage::Export,
    ));
    pb.add(caller_named(
        "_V3stdP3libN6second",
        &[mid],
        1,
        Linkage::Export,
    ));
    let lowered = pb.finish();
    let mut pb = ProgramBuilder::new();
    pb.add(adder("mid", 500, Linkage::Internal));
    pb.add(caller_named(
        "_V3stdP3libN5first",
        &[mid],
        1,
        Linkage::Export,
    ));
    pb.add(caller_named("_V3stdP3libN6second", &[], 1, Linkage::Export));
    let later = pb.finish();
    for with_lowered in [false, true] {
        let mut p = later.clone();
        let mut budget = Budget::for_program(&p);
        if with_lowered {
            budget = budget.with_lowered(Lowered::of(&lowered));
        }
        budget.remaining = 0;
        run(&mut p, &mut budget, crate::Served::default());
        assert_valid(&p);
        let left = calls_to(&p.funcs[first.0 as usize], mid);
        assert_eq!(
            left,
            usize::from(with_lowered),
            "lowered counts: {with_lowered}"
        );
    }
}
