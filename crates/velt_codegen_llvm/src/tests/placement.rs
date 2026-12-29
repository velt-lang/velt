//! Codegen units: placement keeps call-graph components and small callees with their callers.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::units::{plan, plan_apart, plan_groups, GroupCount, Plan};

/// One function of a [`program`]: symbol, statements, the functions it calls (by index).
struct Spec {
    name: String,
    stmts: usize,
    calls: Vec<usize>,
    number: bool,
}

fn spec(name: &str, stmts: usize, calls: &[usize]) -> Spec {
    Spec {
        name: name.into(),
        stmts,
        calls: calls.to_vec(),
        number: false,
    }
}

fn numeric(stmts: usize, calls: &[usize]) -> Spec {
    Spec {
        number: true,
        ..spec("helper", stmts, calls)
    }
}

/// A program whose first function is the exported `velt_main`.
fn program(specs: &[Spec]) -> Program {
    let mut pb = ProgramBuilder::new();
    let ids: Vec<FuncId> = specs.iter().map(|_| pb.reserve()).collect();
    for (i, s) in specs.iter().enumerate() {
        let mut fb = if i == 0 {
            FuncBuilder::export("velt_main", &[], Unit)
        } else {
            FuncBuilder::internal(&s.name, &[], if s.number { I64 } else { Unit })
        };
        let mut b = fb.block();
        let x = fb.local(I64);
        for k in 0..s.stmts {
            fb.assign(b, x, Rvalue::Use(int(k as i128, I64)));
        }
        for &c in &s.calls {
            b = fb.call(
                b,
                Callee::Func(ids[c]),
                vec![],
                specs[c].number.then_some(x),
            );
        }
        fb.ret(
            b,
            if s.number {
                copy_local(x)
            } else {
                Operand::Const(Const::Unit, Unit)
            },
        );
        pb.set(ids[i], fb.finish());
    }
    pb.finish()
}

#[test]
fn repeated_direct_calls_share_one_import_from_another_unit() {
    let make = |sites: usize, weight: usize, caller: usize| {
        program(&[
            spec("main", caller, &vec![1; sites]),
            numeric(weight - 1, &[]),
        ])
    };
    let plan = |p: &Program| crate::units::plan_placed(p, &[0, 1]);
    for sites in 1..=3 {
        assert!(plan(&make(sites, 41, 0)).units[0].imports.is_empty());
    }
    for sites in [4, 8] {
        let mut p = make(sites, 64, 0);
        let split = plan(&p);
        assert_eq!(split.units[0].imports, [1]);
        let target = crate::target::normalize("x86_64-unknown-linux-gnu").unwrap();
        let ir =
            crate::module::emit_unit(&p, &target, true, &split.units[0], &split.shared).unwrap();
        let body = "define available_externally hidden i64 @\"helper\"(";
        assert_eq!(ir.matches(body).count(), 1);
        p.funcs[1].inline = Inline::Never;
        assert!(plan(&p).units[0].imports.is_empty());
        assert!(plan(&make(sites, 65, 0)).units[0].imports.is_empty());
        assert!(plan(&make(sites, 64, 5000)).units[0].imports.is_empty());
    }
}

#[test]
fn sites_from_different_callers_do_not_add_up() {
    let p = program(&[
        spec("main", 0, &[1, 2, 2]),
        spec("other", 0, &[2, 2]),
        numeric(58, &[]),
    ]);
    let split = crate::units::plan_placed(&p, &[0, 0, 1]);
    assert!(split.units[0].imports.is_empty());
}

#[test]
fn repeated_imports_leave_out_object_copies_and_calls_that_return() {
    let make = |stops: bool| {
        let mut p = program(&[
            spec("main", 0, &[2; 4]),
            spec("report", 0, &[]),
            numeric(43, &[1, 1]),
        ]);
        if stops {
            p.funcs[2].blocks.last_mut().unwrap().term = Terminator::Unreachable;
        }
        p
    };
    let plan = |p: &Program| crate::units::plan_placed(p, &[0, 1, 1]);
    assert_eq!(plan(&make(true)).units[0].imports, [2]);
    assert!(plan(&make(false)).units[0].imports.is_empty());
    let mut cycle = make(true);
    if let Terminator::Call { next, .. } = &mut cycle.funcs[2].blocks[1].term {
        *next = BlockId(0);
    }
    assert!(plan(&cycle).units[0].imports.is_empty());
    let copies = program(&[spec("main", 0, &[1; 4]), spec("copy", 43, &[])]);
    assert!(crate::units::plan_placed(&copies, &[0, 1]).units[0]
        .imports
        .is_empty());
}

/// The unit defining each function.
fn owners(plan: &Plan, n: usize) -> Vec<usize> {
    let mut owner = vec![usize::MAX; n];
    for (u, unit) in plan.units.iter().enumerate() {
        for &f in &unit.defines {
            owner[f] = u;
        }
    }
    owner
}

/// Weight of each unit, as `units` measures it.
fn unit_weights(p: &Program, plan: &Plan) -> Vec<usize> {
    let weight = |f: &Function| -> usize { f.blocks.iter().map(|b| b.stmts.len() + 1).sum() };
    plan.units
        .iter()
        .map(|u| u.defines.iter().map(|&f| weight(&p.funcs[f])).sum())
        .collect()
}

/// `velt_main` calls `work0` … `work9`; `work2` calls `callee` (index 11, after all of them).
fn caller_program(callee: Vec<Spec>) -> Program {
    let mut specs = vec![spec("main", 20, &(1..=10).collect::<Vec<_>>())];
    for i in 0..10 {
        let calls: &[usize] = if i == 2 { &[11] } else { &[] };
        specs.push(spec(&format!("work{i}"), 60, calls));
    }
    specs.extend(callee);
    program(&specs)
}

#[test]
fn small_callee_lands_with_its_first_caller() {
    let p = caller_program(vec![spec("helper", 20, &[])]);
    let plan = plan(&p, 3);
    assert_eq!(plan.units.len(), 3);
    let owner = owners(&plan, p.funcs.len());
    // In program order, `helper` would be in the last unit with `work9`.
    assert_eq!(owner[11], owner[3], "{owner:?}");
    assert_ne!(owner[3], owner[10], "{owner:?}");
}

/// A callee too large to join its caller's group (k-nucleotide's `frequencies`) still starts its
/// group next to its caller's, so the units are cut around them.
#[test]
fn large_callee_lands_next_to_its_caller() {
    let p = caller_program(vec![spec("frequencies", 600, &[])]);
    let plan = plan(&p, 3);
    let owner = owners(&plan, p.funcs.len());
    assert_eq!(owner[11], owner[3], "{owner:?}");
    assert_ne!(owner[11], owner[10], "{owner:?}");
}

/// Mutually recursive functions at the end of the program (drop glue of a recursive type) form
/// one component, placed with its first caller.
#[test]
fn recursive_chain_lands_with_its_first_caller() {
    let p = caller_program(vec![
        spec("drop_node", 10, &[12]),
        spec("objdrop_node", 10, &[13]),
        spec("drop_option_node", 10, &[11]),
    ]);
    let plan = plan(&p, 3);
    let owner = owners(&plan, p.funcs.len());
    for f in 11..=13 {
        assert_eq!(owner[f], owner[3], "{owner:?}");
    }
    // Nothing but the unit of `work2` refers to the chain.
    for (u, unit) in plan.units.iter().enumerate() {
        if u != owner[3] {
            assert!(unit.declares.iter().all(|&f| f < 11), "unit {u}: {unit:?}");
        }
    }
}

/// A `main` calling many small functions takes at most half a unit's share of them: the units
/// stay balanced.
#[test]
fn groups_are_capped() {
    let n = 40;
    let mut specs = vec![spec("main", 100, &(1..=n).collect::<Vec<_>>())];
    specs.extend((0..n).map(|i| spec(&format!("f{i}"), 100, &[])));
    let p = program(&specs);
    let plan = plan(&p, 4);
    let weights = unit_weights(&p, &plan);
    let total: usize = weights.iter().sum();
    assert_eq!(weights.len(), 4);
    let owner = owners(&plan, p.funcs.len());
    let with_main = owner.iter().filter(|&&u| u == owner[0]).count();
    assert!(with_main <= 1 + n / 4, "{owner:?}");
    for w in &weights {
        assert!(*w * 4 <= total * 3 / 2, "unbalanced: {weights:?}");
    }
}

/// A huge `main` is a unit of its own; the functions it calls are spread over the others.
#[test]
fn huge_main_stays_balanced() {
    let n = 30;
    let mut specs = vec![spec("main", 20_000, &(1..=n).collect::<Vec<_>>())];
    specs.extend((0..n).map(|i| spec(&format!("f{i}"), 300, &[])));
    let p = program(&specs);
    let plan = plan(&p, 4);
    let owner = owners(&plan, p.funcs.len());
    assert_eq!(plan.units.len(), 4);
    assert_eq!(plan.units[owner[0]].defines, [0]);
    let weights = unit_weights(&p, &plan);
    let others: Vec<usize> = (0..4)
        .filter(|&u| u != owner[0])
        .map(|u| weights[u])
        .collect();
    let (lo, hi) = (others.iter().min(), others.iter().max());
    assert!(
        hi.zip(lo).is_some_and(|(h, l)| h - l <= 301 * 2),
        "{weights:?}"
    );
}

/// A call chain thousands of functions deep (`chain_1000`) is placed without recursion.
#[test]
fn deep_chains_are_placed() {
    let n = 100_000;
    let mut specs = vec![spec("main", 1, &[1])];
    specs.extend((1..n).map(|i| {
        let next: &[usize] = if i + 1 < n { &[i + 1] } else { &[] };
        spec(&format!("g{i}"), 1, next)
    }));
    let p = program(&specs);
    let plan = plan(&p, 4);
    assert_eq!(plan.units.len(), 4);
}

/// One component holding most of the program (sigx's any glue and vtables tie half of its IR
/// into one) is cut into pieces: the units stay balanced, where it used to be one unit.
#[test]
fn large_components_are_cut() {
    // `velt_main` calls `c1`; `c1` … `c40` call each other in a ring, 1,000 statements each.
    let n = 40;
    let mut specs = vec![spec("main", 10, &[1])];
    specs.extend((1..=n).map(|i| spec(&format!("c{i}"), 1_000, &[i % n + 1])));
    let p = program(&specs);
    let plan = plan(&p, 4);
    let weights = unit_weights(&p, &plan);
    let total: usize = weights.iter().sum();
    assert_eq!(weights.len(), 4);
    for w in &weights {
        assert!(*w * 4 <= total * 3 / 2, "unbalanced: {weights:?}");
    }
    // The pieces are runs of the ring in program order.
    let owner = owners(&plan, p.funcs.len());
    let changes = owner.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(changes <= 4, "{owner:?}");
}

/// The root module's functions (`main`, a top-level `helper`, a method `P.get`) of a split
/// program get a unit of their own, the last, and the library units are placed as if they were
/// not there: an edit of the entry file (here its functions grown, and one more of them) leaves
/// every library unit as it was, so their modules come from the build cache.
#[test]
fn the_root_module_gets_a_unit_of_its_own() {
    // `velt_main` → `main` → `helper` (top level: `_V6helper`), which calls the library:
    // `lib0` … `lib7`, each calling the next and a leaf of its own.
    // With `extra`, one more function of `main` comes before the library's, as lowering adds
    // a new function where its module's are: every library function's index moves up by one.
    let specs = |main_stmts: usize, extra: bool| {
        let lib = if extra { 4 } else { 3 };
        let mut s = vec![
            spec("velt_main", 2, &[1]),
            spec("_V4main", main_stmts, &[2]),
            spec("_V6helper", main_stmts, &[lib, lib + 2, lib + 4, lib + 6]),
        ];
        if extra {
            s.push(spec("_V1PM3get", main_stmts, &[lib]));
        }
        for k in 0..8 {
            let next = match k {
                7 => vec![lib + 1 + 2 * k],
                _ => vec![lib + 2 * (k + 1), lib + 1 + 2 * k],
            };
            s.push(spec(&format!("_V3stdP3libN4lib{k}"), 3_000, &next));
            s.push(spec(&format!("_V3stdP3libN4leaf{k}"), 2_000, &[]));
        }
        s
    };
    let before = program(&specs(10, false));
    let after = program(&specs(4_000, true));
    let (plan_before, plan_after) = (plan_apart(&before, 4), plan_apart(&after, 4));
    let own = |p: &Program| -> Vec<usize> {
        (0..p.funcs.len())
            .filter(|&f| crate::units::is_root_module(&p.funcs[f].symbol))
            .collect()
    };
    for (p, pl) in [(&before, &plan_before), (&after, &plan_after)] {
        let last = pl.units.last().expect("units");
        assert_eq!(
            last.defines,
            own(p),
            "the last unit holds the root module only"
        );
        assert!(
            pl.units.len() >= 3,
            "the library is split too: {:?}",
            pl.units
        );
    }
    // The library units define the same functions (by symbol) and import the same bodies.
    let library = |p: &Program, pl: &Plan| -> Vec<(Vec<String>, Vec<String>)> {
        let names = |fs: &[usize]| fs.iter().map(|&f| p.funcs[f].symbol.clone()).collect();
        let n = pl.units.len() - 1;
        (pl.units[..n].iter())
            .map(|u| (names(&u.defines), names(&u.imports)))
            .collect()
    };
    assert_eq!(library(&before, &plan_before), library(&after, &plan_after));
}

/// Each unit's module lists its statics, declarations and bodies in the order of their names,
/// which don't depend on the program's other code: a function lowering numbered differently (a
/// call the program adds elsewhere moves its index) leaves the module text the same.
#[test]
fn a_unit_s_module_does_not_depend_on_function_indices() {
    let specs = |swap: bool| {
        // `main` calls `a`, then `b`, wherever they are.
        let calls: &[usize] = if swap { &[3, 2] } else { &[2, 3] };
        let mut s = vec![spec("velt_main", 2, &[1]), spec("_V4main", 10, calls)];
        let (a, b) = (
            spec("_V3stdP3libN1a", 30, &[]),
            spec("_V3stdP3libN1b", 30, &[]),
        );
        match swap {
            false => s.extend([a, b]),
            true => s.extend([b, a]),
        }
        s
    };
    let ir = |p: &Program| {
        let unit = crate::units::Unit {
            defines: vec![1],
            declares: vec![2, 3],
            ..Default::default()
        };
        let target = crate::target::normalize("x86_64-unknown-linux-gnu").unwrap();
        crate::module::emit_unit(p, &target, true, &unit, &Default::default()).unwrap()
    };
    let (first, second) = (program(&specs(false)), program(&specs(true)));
    // `main`'s calls name the two by symbol in both; only the declarations' order could differ.
    assert_eq!(ir(&first), ir(&second));
}

/// Which symbols are the root module's (`units::is_root_module`): items named without a module,
/// their members, instances, suffixes and closures; not other modules', std's, glue or the entry.
#[test]
fn root_module_symbols() {
    use crate::units::is_root_module;
    for own in [
        "_V4main",
        "_V6helper",
        "_V1PM3get",
        "_V3sum_T3i64",
        "_V4main$poll",
        "_V4mainN17_7bclosure_230_7d",
        "_V6helperN17_7bclosure_230_7d",
        "_V7_23main",
        "_V7_23mainN17_7bclosure_230_7d",
    ] {
        assert!(is_root_module(own), "{own} is the root module's");
    }
    for other in [
        "_V4utilN3foo",
        "_V4utilN1fN17_7bclosure_230_7d",
        "_V3stdP2fsN8readFile",
        "_V13http_2dserverP2h2P8outboundN10pumpStream",
        "_V3libP1mN7_23main",
        "_Gdrop_5Point",
        "velt_main",
        "velt_test_panic",
        "_V9broken",
    ] {
        assert!(!is_root_module(other), "{other} is not the root module's");
    }
}

/// Placement by content: a function whose body grows stays in its unit, and so does every other
/// function, with the same imports, so the other units' modules are the same as before the edit.
#[test]
fn an_edit_moves_nothing_between_content_placed_units() {
    let make = |grown: usize| {
        let mut specs = vec![spec("main", 10, &(1..=40).collect::<Vec<_>>())];
        for i in 1..=40 {
            let stmts = if i == 7 { 1_500 + grown } else { 1_500 };
            specs.push(spec(&format!("f{i}"), stmts, &[40 + i]));
        }
        for i in 1..=40 {
            specs.push(spec(&format!("h{i}"), 5, &[]));
        }
        program(&specs)
    };
    let (before, after) = (make(0), make(400));
    let (a, b) = (
        plan_groups(&before, GroupCount::Fixed(8)),
        plan_groups(&after, GroupCount::Fixed(8)),
    );
    assert!(a.units.len() > 4, "{} units", a.units.len());
    assert_eq!(
        owners(&a, before.funcs.len()),
        owners(&b, after.funcs.len())
    );
    for (ua, ub) in a.units.iter().zip(&b.units) {
        assert_eq!(ua.imports, ub.imports);
        assert_eq!(ua.statics, ub.statics);
    }
    // The contiguous split, cut by weight, moves functions on the same edit.
    let (c, d) = (plan_apart(&before, 8), plan_apart(&after, 8));
    assert_ne!(
        owners(&c, before.funcs.len()),
        owners(&d, after.funcs.len())
    );
    // A small helper goes with its caller while their group stays under the cap.
    let owner = owners(&a, before.funcs.len());
    for i in 1..=40 {
        assert_eq!(owner[i], owner[40 + i], "f{i} and h{i}");
    }
}

/// By size, std's code and the program's own go to units of their own: an edit of the program
/// recompiles none of std's units, and the program's code is in smaller units.
#[test]
fn std_and_the_programs_code_get_units_of_their_own() {
    let mut specs = vec![spec("main", 10, &(1..=60).collect::<Vec<_>>())];
    for i in 1..=30 {
        specs.push(spec(&format!("_V3stdP4langN3s{i}"), 1_500, &[]));
    }
    for i in 1..=30 {
        specs.push(spec(&format!("_V4app{i}"), 1_500, &[]));
    }
    let p = program(&specs);
    let plan = plan_groups(&p, GroupCount::BySize);
    let owner = owners(&plan, p.funcs.len());
    let std_units: std::collections::BTreeSet<usize> = (1..=30).map(|f| owner[f]).collect();
    let own_units: std::collections::BTreeSet<usize> = (31..=60).map(|f| owner[f]).collect();
    assert!(
        std_units.is_disjoint(&own_units),
        "{std_units:?} {own_units:?}"
    );
    // 45,000 statements of std in units of 24,000; 45,000 of the program's in units of 4,000.
    assert!(std_units.len() <= 2, "{std_units:?}");
    assert!(own_units.len() >= 8, "{own_units:?}");
}

/// std's module-state hooks and module state's functions go to a unit of their own, apart from
/// std's code and the program's: a program's first module-level `let` makes more of them live,
/// and among std's units they changed the units they landed in, among the program's they moved
/// its other functions between units (#2943).
#[test]
fn module_state_code_gets_a_unit_of_its_own() {
    let mut specs = vec![spec("main", 10, &(1..=51).collect::<Vec<_>>())];
    for i in 1..=30 {
        specs.push(spec(&format!("_V3stdP4langN3s{i}"), 1_500, &[]));
    }
    for i in 1..=5 {
        let name = format!("_V3stdP4langP5hooksP14module__blocksN4h{i}");
        specs.push(spec(&name, 300, &[]));
    }
    for i in 1..=5 {
        let name = format!("_V3stdP4langP5hooksP13sched__moduleN4m{i}");
        specs.push(spec(&name, 300, &[]));
    }
    specs.push(spec("_Gmodule_state", 100, &[]));
    for i in 1..=10 {
        specs.push(spec(&format!("_V4app{i}"), 1_500, &[]));
    }
    let p = program(&specs);
    let plan = plan_groups(&p, GroupCount::BySize);
    let owner = owners(&plan, p.funcs.len());
    let units = |fs: std::ops::RangeInclusive<usize>| -> std::collections::BTreeSet<usize> {
        fs.map(|f| owner[f]).collect()
    };
    let (std_units, state_units, own_units) = (units(1..=30), units(31..=41), units(42..=51));
    assert_eq!(state_units.len(), 1, "{state_units:?}");
    assert!(
        std_units.is_disjoint(&state_units),
        "{std_units:?} {state_units:?}"
    );
    assert!(
        own_units.is_disjoint(&state_units),
        "{own_units:?} {state_units:?}"
    );
}

/// A helper that several groups call starts a group of its own: a new caller earlier in the
/// program (the first call of a std function) moves it to no other unit, and nothing after it
/// either (#2943). A helper with one caller still goes with it.
#[test]
fn a_new_caller_moves_no_shared_helper() {
    let make = |new_caller: bool| {
        // [n] a1..a20 (each 1,500 statements; a(2k-1) and a(2k) share the helper h(k), a(2k-1)
        // also calls its own helper o(k)), h1..h10, o1..o10.
        let mut names: Vec<(String, usize, Vec<String>)> = vec![];
        if new_caller {
            names.push((
                "_V3stdP4langN1n".into(),
                1_500,
                vec!["_V3stdP4langN2h1".into()],
            ));
        }
        for i in 1..=20usize {
            let k = i.div_ceil(2);
            let mut calls = vec![format!("_V3stdP4langN2h{k}")];
            if i % 2 == 1 {
                calls.push(format!("_V3stdP4langN2o{k}"));
            }
            names.push((format!("_V3stdP4langN2a{i}"), 1_500, calls));
        }
        for k in 1..=10 {
            names.push((format!("_V3stdP4langN2h{k}"), 5, vec![]));
            names.push((format!("_V3stdP4langN2o{k}"), 5, vec![]));
        }
        let index = |s: &str| names.iter().position(|(n, _, _)| n == s).expect("defined") + 1;
        // main calls the callers (a helper's first referrer must be on its side to join it).
        let callers: Vec<usize> = (names.iter().enumerate())
            .filter(|(_, (n, _, _))| !n.contains("N2h") && !n.contains("N2o"))
            .map(|(i, _)| i + 1)
            .collect();
        let mut specs = vec![spec("main", 10, &callers)];
        for (name, stmts, calls) in &names {
            let callees: Vec<usize> = calls.iter().map(|c| index(c)).collect();
            specs.push(spec(name, *stmts, &callees));
        }
        let p = program(&specs);
        let plan = plan_groups(&p, GroupCount::Fixed(8));
        let owner = owners(&plan, p.funcs.len());
        (p.funcs.iter().map(|f| f.symbol.clone()))
            .zip(owner)
            .collect::<std::collections::BTreeMap<String, usize>>()
    };
    let (before, after) = (make(false), make(true));
    for (name, unit) in &before {
        if name != "main" {
            assert_eq!(after.get(name), Some(unit), "{name} moved");
        }
    }
    for k in 1..=10 {
        let own = format!("_V3stdP4langN2o{k}");
        let caller = format!("_V3stdP4langN2a{}", 2 * k - 1);
        assert_eq!(
            before[&own], before[&caller],
            "o{k} goes with its one caller"
        );
    }
}

/// A helper that the shared rule split off from its first referrer's group is imported into that
/// referrer's unit up to `SPLIT_IMPORT_WEIGHT`, where before the split LLVM could inline it (std's
/// `between` into `fixedText`: to_fixed +26.8% without it, #2943), and into the other callers'
/// units only up to the ordinary limit, as before the split. A callee of the same weight that was
/// never split off (a std helper the program's code calls) is imported only up to that limit.
#[test]
fn a_split_helper_is_imported_into_its_first_referrers_unit() {
    // [0] main -> a1, a2 (std, 1,500 statements each, both calling the helper h, 200), and
    // app_f (the program's, calling the std helper s, 200, which only it calls).
    let specs = vec![
        spec("main", 10, &[1, 2, 5]),
        spec("_V3stdP4langN2a1", 1_500, &[3]),
        spec("_V3stdP4langN2a2", 1_500, &[3]),
        spec("_V3stdP4langN1h", 200, &[]),
        spec("_V3stdP4langN1s", 200, &[]),
        spec("app_f", 1_500, &[4]),
    ];
    let p = program(&specs);
    let plan = plan_groups(&p, GroupCount::Fixed(8));
    let owner = owners(&plan, p.funcs.len());
    let has = |u: usize, f: usize| owner[f] == u || plan.units[u].imports.contains(&f);
    assert!(
        has(owner[1], 3),
        "h's body in its first referrer's unit: {owner:?} {plan:?}"
    );
    if owner[2] != owner[1] {
        assert!(
            !plan.units[owner[2]].imports.contains(&3),
            "h imported into a later caller's unit: {plan:?}"
        );
    }
    if owner[4] != owner[5] {
        assert!(
            !plan.units[owner[5]].imports.contains(&4),
            "s imported: {plan:?}"
        );
    }
}
