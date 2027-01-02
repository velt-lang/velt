//! The inliner's growth budget: how it is shared out among callers (module docs, #2753).

use super::*;

/// A hot loop's small callee stays inlined however much other code the program holds: code that
/// wants more of the budget than is left (here an uncalled function with 200 calls of a small
/// callee, glue a library may have) is cut to its share, or as the standard library's gets none,
/// and visited first or last it doesn't take the loop's (#2753).
#[test]
fn other_code_does_not_take_a_hot_loops_share_of_the_budget() {
    for name in ["glue", "_V3stdP4glueN4glue"] {
        for cold_first in [false, true] {
            for with_cold in [false, true] {
                let mut pb = ProgramBuilder::new();
                let small = pb.add(adder("small", 35, Linkage::Internal));
                let hot = pb.add(adder("hot", 100, Linkage::Internal));
                let cold = |pb: &mut ProgramBuilder| {
                    pb.add(caller_named(name, &[small], 200, Linkage::Export))
                };
                if with_cold && cold_first {
                    cold(&mut pb);
                }
                let main = pb.add(looping_caller(&[hot]));
                if with_cold && !cold_first {
                    cold(&mut pb);
                }
                let mut p = pb.finish();
                inline(&mut p);
                assert_eq!(
                    calls_to(&p.funcs[main.0 as usize], hot),
                    0,
                    "{name}, with_cold {with_cold}, cold_first {cold_first}"
                );
            }
        }
    }
}

/// A library function's inlining depends on it and its callees only: its hot loop's callee is
/// inlined whether other library code (an uncalled function with 200 calls of a small callee) is
/// there or not, visited first or last. With one allowance for all of them, code visited first
/// spent it, so a std function compiled differently in every program and an edit of the entry
/// file recompiled library codegen units it did not touch (#2943).
#[test]
fn a_library_function_s_inlining_does_not_depend_on_other_code() {
    for greedy_first in [false, true] {
        for with_greedy in [false, true] {
            let mut pb = ProgramBuilder::new();
            let small = pb.add(adder("_V3stdP3libN5small", 35, Linkage::Internal));
            let hot = pb.add(adder("_V3stdP3libN3hot", 100, Linkage::Internal));
            let greedy = |pb: &mut ProgramBuilder| {
                let name = "_V3stdP3libN6greedy";
                pb.add(caller_named(name, &[small], 200, Linkage::Export))
            };
            if with_greedy && greedy_first {
                greedy(&mut pb);
            }
            let looping = pb.add(looping_caller_named("_V3stdP3libN4loop", &[hot]));
            if with_greedy && !greedy_first {
                greedy(&mut pb);
            }
            let mut p = pb.finish();
            // A program budget that pays for the hot loop's two calls and little more.
            let mut budget = Budget::for_program(&p);
            budget.remaining = 2 * cost(&p.funcs[hot.0 as usize]) + 10;
            run(&mut p, &mut budget, crate::Served::default());
            assert_valid(&p);
            assert_eq!(
                calls_to(&p.funcs[looping.0 as usize], hot),
                0,
                "with_greedy {with_greedy}, greedy_first {greedy_first}"
            );
        }
    }
}

/// A library function spends an allowance of its own, not the program's budget: a library hog
/// (200 calls of a small callee) inlines what its allowance pays for, and `main`'s hot loop still
/// gets its callee, a library one past `SHARE_COST` (`Map.set`'s grow path, for which nothing is
/// set aside) or one of the program's own, with a budget that pays for nothing more. When library
/// functions shared the budget, the hog visited first took it and the library callee's calls
/// stayed calls.
#[test]
fn a_library_function_does_not_take_the_programs_budget() {
    for name in ["_V3stdP3mapN4slow", "slow"] {
        let mut pb = ProgramBuilder::new();
        let small = pb.add(adder("small", 35, Linkage::Internal));
        let slow = pb.add(adder(name, SHARE_COST as usize + 50, Linkage::Internal));
        let hog = pb.add(caller_named(
            "_V3stdP3libN3hog",
            &[small],
            200,
            Linkage::Export,
        ));
        let main = pb.add(looping_caller(&[slow]));
        let mut p = pb.finish();
        let mut budget = Budget::for_program(&p);
        budget.remaining = 2 * cost(&p.funcs[slow.0 as usize]) + 10;
        run(&mut p, &mut budget, crate::Served::default());
        assert_valid(&p);
        let left = calls_to(&p.funcs[hog.0 as usize], small);
        assert!(
            left > 0 && left < 200,
            "{name}: the hog spent its own: {left}"
        );
        assert_eq!(calls_to(&p.funcs[main.0 as usize], slow), 0, "{name}");
    }
}

/// The standard library's functions (its Velt functions and its C exports, a scheduler thread's
/// entry) spend allowances of their own: two that each want four calls of a small callee inline
/// as many, whatever is left of the program's budget, and whichever is visited first.
#[test]
fn each_standard_library_function_spends_its_own_allowance() {
    for (a, b) in [
        ("_V3stdP3libN1a", "_V3stdP3libN1b"),
        ("std_sched_a", "std_sched_b"),
    ] {
        let mut pb = ProgramBuilder::new();
        let small = pb.add(adder("small", 35, Linkage::Internal));
        let a = pb.add(caller_named(a, &[small], 4, Linkage::Export));
        let b = pb.add(caller_named(b, &[small], 4, Linkage::Export));
        let mut p = pb.finish();
        let mut budget = Budget::for_program(&p);
        budget.remaining = 0;
        run(&mut p, &mut budget, crate::Served::default());
        assert_valid(&p);
        let left = |f: FuncId| calls_to(&p.funcs[f.0 as usize], small);
        // Its size plus its slack pays for one call outside a loop.
        assert_eq!((left(a), left(b)), (3, 3), "each inlines one");
    }
}

/// A library function's allowance in a small program is its size plus some slack for any call, and
/// more for its calls in loops: a callee too big for the first is inlined into a
/// loop and stays a call outside one. Every library function's code then grows about as much as
/// it did with the shared budget, which velt_opt's later passes pay for in every build: with
/// `LOOP_COST` for any call, examples/apps/todo-api's warm release build retired 7.7% more
/// instructions.
#[test]
fn a_library_function_s_calls_in_loops_have_more_allowance() {
    let mut pb = ProgramBuilder::new();
    let mid = pb.add(adder("_V3stdP3libN3mid", 100, Linkage::Internal));
    let plain = pb.add(caller_named(
        "_V3stdP3libN5plain",
        &[mid],
        1,
        Linkage::Export,
    ));
    let looping = pb.add(looping_caller_named("_V3stdP3libN4loop", &[mid]));
    let mut p = pb.finish();
    let mut budget = Budget::for_program(&p);
    budget.remaining = 0;
    run(&mut p, &mut budget, crate::Served::default());
    assert_valid(&p);
    assert_eq!(
        calls_to(&p.funcs[plain.0 as usize], mid),
        1,
        "outside a loop"
    );
    assert_eq!(calls_to(&p.funcs[looping.0 as usize], mid), 0, "in a loop");
}

/// What a hot loop wants counts its callee at the size the callee will have when the loop's
/// function is visited: `wrapper`'s own visit inlines `inner` first, and a share set aside for
/// `wrapper` as it was would not pay for it, the rest going to a library function visited before
/// `main`.
#[test]
fn a_callee_counts_at_the_size_it_grows_to_before_its_caller_is_visited() {
    for hog_first in [false, true] {
        let mut pb = ProgramBuilder::new();
        let inner = pb.add(adder("inner", 30, Linkage::Export));
        let wrapper = pb.add(caller_named("wrapper", &[inner], 1, Linkage::Internal));
        let small = pb.add(adder("small", 30, Linkage::Internal));
        let hog = |pb: &mut ProgramBuilder| {
            pb.add(caller_named(
                "_V3stdP3libN3hog",
                &[small],
                200,
                Linkage::Export,
            ))
        };
        if hog_first {
            hog(&mut pb);
        }
        let main = pb.add(looping_caller(&[wrapper]));
        if !hog_first {
            hog(&mut pb);
        }
        let mut p = pb.finish();
        let inner_cost = cost(&p.funcs[inner.0 as usize]);
        let grown = cost(&p.funcs[wrapper.0 as usize]) + inner_cost;
        let mut budget = Budget::for_program(&p);
        // `wrapper`'s call of `inner`, `main`'s two calls of the grown `wrapper`, and a little
        // over (splicing adds a few statements), less than one more call of `small`.
        budget.remaining = inner_cost + 2 * grown + 10;
        run(&mut p, &mut budget, crate::Served::default());
        assert_valid(&p);
        assert_eq!(calls_to(&p.funcs[wrapper.0 as usize], inner), 0);
        assert_eq!(
            calls_to(&p.funcs[main.0 as usize], wrapper),
            0,
            "hog_first {hog_first}"
        );
    }
}

/// Each call is inlined whole or not at all: two callers each wanting one call of 100 from a budget
/// of 150 get a level of 75, which neither call fits, yet one of them is inlined (the second takes
/// what the first left) rather than the budget going unspent.
#[test]
fn a_share_too_small_for_a_call_goes_to_the_next_caller() {
    let mut pb = ProgramBuilder::new();
    let hot = pb.add(adder("hot", 99, Linkage::Export));
    let mut first = looping_caller(&[hot]);
    first.symbol = "first".into();
    let first = pb.add(first);
    let mut second = looping_caller(&[hot]);
    second.symbol = "second".into();
    let second = pb.add(second);
    let mut p = pb.finish();
    // One site each: `looping_caller` calls each callee twice, so keep the first call only.
    for f in [first, second] {
        let body = &mut p.funcs[f.0 as usize];
        let call = (body.blocks.iter()).position(|b| matches!(b.term, Terminator::Call { .. }));
        let next = match &body.blocks[call.unwrap()].term {
            Terminator::Call { next, .. } => *next,
            _ => unreachable!(),
        };
        let second_call = next.0 as usize;
        if let Terminator::Call { next, .. } = body.blocks[second_call].term.clone() {
            body.blocks[second_call].term = Terminator::Goto(next);
        }
    }
    assert_valid(&p);
    let size = cost(&p.funcs[hot.0 as usize]);
    let mut budget = Budget::for_program(&p);
    budget.remaining = size * 3 / 2;
    run(&mut p, &mut budget, crate::Served::default());
    assert_valid(&p);
    let left =
        calls_to(&p.funcs[first.0 as usize], hot) + calls_to(&p.funcs[second.0 as usize], hot);
    assert_eq!(left, 1, "one of the two calls inlined");
}

/// What a round of [`run`] sets aside for each function when the budget is short (`wants` with
/// nothing left).
fn wants_of(p: &Program) -> Vec<u64> {
    let (mut state, sccs) = round(p, &Default::default());
    let budget = Budget {
        dropped: Default::default(),
        program: 0,
        remaining: 0,
        own: FxHashMap::default(),
        set_aside: vec![],
        set_aside_total: 0,
        cycles: FxHashMap::default(),
        brought: FxHashMap::default(),
        hint_origins: FxHashMap::default(),
        made_direct: FxHashMap::default(),
        small: true,
    };
    wants(p, &mut state, &budget, &sccs)
}

/// A call the round before made direct through a known vtable (`Budget::made_direct`: an
/// object's drop glue, what `heap_sroa` needs inlined to replace the object) is inlined however
/// little of the budget the glue visited first or last left. Charged, the object stayed on the
/// heap when it came after glue that spent the rest (a loop's `DataView`), and was replaced when
/// it came before.
#[test]
fn a_call_made_direct_through_a_known_vtable_is_inlined_whatever_is_left() {
    for hog_first in [false, true] {
        for made_direct in [false, true] {
            let mut pb = ProgramBuilder::new();
            let small = pb.add(adder("small", 35, Linkage::Internal));
            let drop = pb.add(adder("_Gobjdrop_3Obj", 35, Linkage::Internal));
            let hog = |pb: &mut ProgramBuilder| {
                pb.add(caller_named("_Gdrop_3Hog", &[small], 200, Linkage::Export))
            };
            if hog_first {
                hog(&mut pb);
            }
            let main = pb.add(looping_caller(&[drop]));
            if !hog_first {
                hog(&mut pb);
            }
            pb.add(caller_named("other", &[drop], 1, Linkage::Export));
            let mut p = pb.finish();
            let mut budget = Budget::for_program(&p);
            // The rounds before spent all but a little.
            budget.remaining = 20;
            if made_direct {
                budget.made_direct.insert(main, vec![drop]);
            }
            run(&mut p, &mut budget, crate::Served::default());
            assert_valid(&p);
            let kept = calls_to(&p.funcs[main.0 as usize], drop);
            let at = format!("hog_first {hog_first}, made_direct {made_direct}");
            assert_eq!(kept, if made_direct { 0 } else { 2 }, "{at}");
            assert!(budget.made_direct.is_empty(), "taken by the round: {at}");
        }
    }
}

/// `step` (named `name`) calls the small `helper` `times` times, `main` calls `step` twice in a
/// loop, and `other` calls it too (so it is not called once): `(program, main, step)`.
fn stepping(name: &str, times: usize) -> (Program, FuncId, FuncId) {
    let mut pb = ProgramBuilder::new();
    let helper = pb.add(adder("helper", 30, Linkage::Internal));
    let step = pb.add(caller_named(name, &[helper], times, Linkage::Internal));
    pb.add(caller_named("other", &[step], 1, Linkage::Export));
    let main = pb.add(looping_caller(&[step]));
    (pb.finish(), main, step)
}

#[test]
fn a_share_is_what_the_visit_charges() {
    // `step` grows by its helpers and by what splicing them adds (an argument and a return
    // each), past `SHARE_COST`: the program's own step, so `main`'s share is its two copies at
    // the size `step` has once visited.
    let (p, main, step) = stepping("step", 11);
    let wants = wants_of(&p);
    let mut q = p.clone();
    inline(&mut q);
    let visited = cost(&q.funcs[step.0 as usize]);
    assert!(visited > SHARE_COST, "{visited}");
    assert_eq!(calls_to(&q.funcs[main.0 as usize], step), 0);
    assert_eq!(wants[main.0 as usize], 2 * visited);
}

#[test]
fn a_share_counts_what_free_callees_add() {
    // `step` grows by callees inlined without a charge, a trivial one called several times and a
    // bigger one called only here: each adds its body and what splicing it adds (an argument and
    // a return), and `main`'s share is its two copies at the size `step` has once visited.
    for (adds, times) in [(TRIVIAL_COST as usize - 2, 5), (100, 1)] {
        let mut pb = ProgramBuilder::new();
        let helper = pb.add(adder("helper", adds, Linkage::Internal));
        let step = pb.add(caller_named("step", &[helper], times, Linkage::Internal));
        pb.add(caller_named("other", &[step], 1, Linkage::Export));
        let main = pb.add(looping_caller(&[step]));
        let p = pb.finish();
        let free = cost(&p.funcs[helper.0 as usize]);
        assert!((free <= TRIVIAL_COST) == (times > 1), "{free}");
        let wants = wants_of(&p);
        assert_eq!(
            wants[step.0 as usize], 0,
            "{adds}: inlined without a charge"
        );
        let mut q = p.clone();
        inline(&mut q);
        assert_eq!(calls_to(&q.funcs[step.0 as usize], helper), 0);
        assert_eq!(calls_to(&q.funcs[main.0 as usize], step), 0);
        let visited = cost(&q.funcs[step.0 as usize]);
        assert!(visited > SMALL_COST, "{visited}");
        assert_eq!(wants[main.0 as usize], 2 * visited, "{adds}");
    }
}

#[test]
fn a_share_is_not_set_aside_for_a_large_library_callee() {
    // The same step in std, past `SHARE_COST` (by its own calls: its allowance, its size plus
    // its slack, doesn't grow it that far): a library callee that big gets nothing set aside.
    let (p, main, step) = stepping("_V3stdP4stepN4step", SHARE_COST as usize);
    let wants = wants_of(&p);
    let mut q = p.clone();
    inline(&mut q);
    assert!(cost(&q.funcs[step.0 as usize]) > SHARE_COST);
    assert_eq!(wants[main.0 as usize], 0);
}

#[test]
fn a_share_counts_a_callee_that_its_visit_makes_a_leaf() {
    // `reader` calls `get` (a leaf, inlined as one), so once visited it is a leaf too, past
    // `SMALL_COST`: `main` calls it twice outside a loop, inlined at the leaf limit, and its share
    // is the two copies.
    let mut pb = ProgramBuilder::new();
    let get = pb.add(adder("get", 80, Linkage::Internal));
    let reader = pb.add(caller_named("reader", &[get], 1, Linkage::Internal));
    pb.add(caller_named("other", &[get, reader], 1, Linkage::Export));
    let main = pb.add(caller(&[reader], 2));
    let p = pb.finish();
    let wants = wants_of(&p);
    let mut q = p.clone();
    inline(&mut q);
    let visited = cost(&q.funcs[reader.0 as usize]);
    assert!(visited > SMALL_COST && visited <= LEAF_COST, "{visited}");
    assert_eq!(calls_to(&q.funcs[main.0 as usize], reader), 0);
    assert_eq!(wants[main.0 as usize], 2 * visited);
}

/// A program may double up to the knee, and grows by a quarter of the rest past it: a program
/// that uses `fetch` (about 360,000) no longer doubles, while every benchmark program but such a
/// one (51,000 at most) keeps the budget it had.
#[test]
fn large_programs_grow_by_a_quarter_past_the_knee() {
    use crate::inline::budget::growth_for;
    for size in [0, 1_000, 51_000, BUDGET_KNEE] {
        assert_eq!(growth_for(size), size + BUDGET_SLACK);
    }
    assert_eq!(growth_for(BUDGET_KNEE + 4), BUDGET_KNEE + 1 + BUDGET_SLACK);
    assert_eq!(
        growth_for(360_000),
        BUDGET_KNEE + (360_000 - BUDGET_KNEE) / 4 + BUDGET_SLACK
    );
    assert!(growth_for(360_000) < 360_000 / 2);
}

/// A program of `pad` statements with a library function that calls a small callee twice in a loop
/// and four times outside, and another that calls one `greedy` times: what the first has left of each.
fn library_calls_left(pad: usize, greedy: usize) -> (usize, usize) {
    let mut pb = ProgramBuilder::new();
    let small = pb.add(adder("small", 35, Linkage::Internal));
    let hot = pb.add(adder("hot", 45, Linkage::Internal));
    pb.add(caller_named(
        "_V3stdP3libN6greedy",
        &[small],
        greedy,
        Linkage::Export,
    ));
    let plain = pb.add(caller_named("_V3stdP3libN1a", &[small], 4, Linkage::Export));
    let looping = pb.add(looping_caller_named("_V3stdP3libN4loop", &[hot]));
    pb.add(adder("_V4mainN3pad", pad, Linkage::Internal));
    let mut p = pb.finish();
    inline(&mut p);
    let left = |f: FuncId, callee| calls_to(&p.funcs[f.0 as usize], callee);
    (left(plain, small), left(looping, hot))
}

/// A library function of a large program has an allowance of its own too, a smaller one: it inlines the
/// calls in its loop, and outside one fewer than in a small program; and as many whatever other code the
/// program holds (sharing one budget, a statement more anywhere changed it, and its codegen unit with
/// it).
#[test]
fn library_functions_of_a_large_program_have_an_allowance_of_their_own() {
    let large = BUDGET_KNEE as usize;
    assert_eq!(library_calls_left(10, 0), (3, 0), "a small program");
    for (pad, greedy) in [(large, 0), (large + 1, 1), (4 * large, 20), (large, 3_000)] {
        assert_eq!(library_calls_left(pad, greedy), (4, 0), "{pad}, {greedy}");
    }
}

/// The program's own code of a large program shares what its own size allows: the library's size adds
/// nothing, as its functions spend nothing of it.
#[test]
fn the_budget_of_a_large_program_is_of_its_own_code() {
    let mut pb = ProgramBuilder::new();
    let main = pb.add(adder("_V4main", 1_000, Linkage::Export));
    let big = BUDGET_KNEE as usize;
    pb.add(adder("_V3stdP3libN3big", big, Linkage::Internal));
    let p = pb.finish();
    let own = cost(&p.funcs[main.0 as usize]);
    assert_eq!(Budget::for_program(&p).remaining, own + BUDGET_SLACK);
}

/// Past the knee the called-once rule reads live call counts (`Budget::count_copy`), as main's
/// shared budget did: once one of a callee's two callers has inlined it, the other finds it
/// called once and inlines it free, so the budget pays for one copy. With the round's starting
/// counts it paid for both, and bench/proxy/member_call_route's `main` ran out before its `any`
/// call glue (124.3M instructions against main's 25.2M).
#[test]
fn past_the_knee_a_callees_last_caller_finds_it_called_once() {
    for small in [true, false] {
        let mut pb = ProgramBuilder::new();
        let mid = pb.add(adder("mid", 30, Linkage::Internal));
        let first = pb.add(caller_named("first", &[mid], 1, Linkage::Export));
        let second = pb.add(caller_named("second", &[mid], 1, Linkage::Export));
        let mut p = pb.finish();
        let size = cost(&p.funcs[mid.0 as usize]);
        let mut budget = Budget::for_program(&p);
        budget.small = small;
        budget.remaining = 100_000;
        run(&mut p, &mut budget, crate::Served::default());
        assert_valid(&p);
        let left = |f: FuncId| calls_to(&p.funcs[f.0 as usize], mid);
        assert_eq!((left(first), left(second)), (0, 0), "small: {small}");
        let copies = if small { 2 } else { 1 };
        assert_eq!(100_000 - budget.remaining, copies * size, "small: {small}");
    }
}
