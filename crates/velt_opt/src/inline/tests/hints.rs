//! Call-site hints (`Function::inline_calls`, `hints.rs`) through inlining (#4381).

use super::*;

/// The inliner's rounds, then `hints::settle` and `hints::check`, as the `Speed` pipeline runs
/// them.
fn inline_and_settle(p: &mut Program) {
    let mut budget = Budget::for_program(p);
    run(p, &mut budget, crate::Served::default());
    assert_valid(p);
    super::super::hints::settle(p, &budget.hint_origins);
    super::super::hints::check(p, true);
}

/// `name`, internal, calling `child` twice and hinting it: an inline `Promise.all`'s poll.
fn join(name: &str, child: FuncId) -> Function {
    let mut f = caller_named(name, &[child], 2, Linkage::Internal);
    f.inline_calls = vec![child];
    f
}

/// A hinting function (an inline `Promise.all`'s poll, calling its child twice) inlined into its
/// caller brings its hint with the calls it brings, and the check keeps the hint in both: every
/// function calling the child hints it for that one join.
#[test]
fn an_inlined_hinting_function_brings_its_hints_to_its_caller() {
    let mut pb = ProgramBuilder::new();
    let child = pb.add(adder("child", 500, Linkage::Internal));
    let parent = pb.add(join("parent", child));
    // `main` calls `parent` once (inlined there) and `outer` calls it twice, so `parent` stays.
    let main = pb.add(caller(&[parent], 1));
    let outer = pb.add(caller_named("outer", &[parent], 2, Linkage::Export));
    let mut p = pb.finish();
    let mut budget = Budget::for_program(&p);
    run(&mut p, &mut budget, crate::Served::default());
    let main_f = &p.funcs[main.0 as usize];
    assert_eq!(calls_to(main_f, parent), 0);
    assert_eq!(calls_to(main_f, child), 2);
    assert_eq!(main_f.inline_calls, [child]);
    super::super::hints::settle(&mut p, &budget.hint_origins);
    super::super::hints::check(&mut p, true);
    for f in [parent, main, outer] {
        let calls = calls_to(&p.funcs[f.0 as usize], child) > 0;
        let hinted = p.funcs[f.0 as usize].inline_calls.contains(&child);
        assert_eq!(hinted, calls, "{}", p.funcs[f.0 as usize].symbol);
    }
}

/// Two joins of one child in two functions, both inlined into `main` (#4381's review, `p7_indep`):
/// `main` hints the child for two joins, so no function keeps the hint.
#[test]
fn two_joins_inlined_into_one_caller_drop_the_hint() {
    let mut pb = ProgramBuilder::new();
    let child = pb.add(adder("child", 500, Linkage::Internal));
    let a = pb.add(join("a", child));
    let b = pb.add(join("b", child));
    let main = pb.add(caller(&[a, b], 1));
    let mut p = pb.finish();
    inline_and_settle(&mut p);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], a), 0);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], child), 4);
    assert!(p.funcs.iter().all(|f| f.inline_calls.is_empty()));
}

/// `main` joins the child itself and `a`'s join over it is inlined into it: two joins.
#[test]
fn an_own_join_and_an_inlined_join_drop_the_hint() {
    let mut pb = ProgramBuilder::new();
    let child = pb.add(adder("child", 500, Linkage::Internal));
    let a = pb.add(join("a", child));
    let mut m = caller(&[child, a], 1);
    m.inline_calls = vec![child];
    let main = pb.add(m);
    let mut p = pb.finish();
    inline_and_settle(&mut p);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], a), 0);
    assert!(p.funcs.iter().all(|f| f.inline_calls.is_empty()));
}

/// `p`'s join inlined into `m`, `m` inlined into `main`, `p` kept for `outer`: one join.
#[test]
fn a_join_inlined_twice_over_keeps_the_hint() {
    let mut pb = ProgramBuilder::new();
    let child = pb.add(adder("child", 500, Linkage::Internal));
    let p0 = pb.add(join("p", child));
    let m = pb.add(caller_named("m", &[p0], 1, Linkage::Internal));
    let main = pb.add(caller(&[m], 1));
    pb.add(caller_named("outer", &[p0], 2, Linkage::Export));
    let mut p = pb.finish();
    inline_and_settle(&mut p);
    assert_eq!(calls_to(&p.funcs[main.0 as usize], m), 0);
    assert!(p.funcs[main.0 as usize].inline_calls.contains(&child));
}
