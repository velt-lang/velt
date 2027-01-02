//! Codegen units: the split, cross-unit linkage, imports and per-unit statics.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::module::emit_unit;
use crate::target::normalize;
use crate::units::{
    by_content, count_for, executor_apart, plan, plan_executor, plan_placed, unit_count, Unit,
};

/// `a` (tiny), `b` (calls `a`), `c` (calls `b`; returns a vtable static holding `a`'s address)
/// and `velt_main` (calls `c` and `a`, reads the vtable): 2 + 62 + 63 + 65 weight.
fn program() -> Program {
    let mut pb = ProgramBuilder::new();
    let filler = |fb: &mut FuncBuilder, b: BlockId, n: usize| {
        let x = fb.local(I64);
        for i in 0..n {
            fb.assign(b, x, Rvalue::Use(int(i as i128, I64)));
        }
    };
    let a = {
        let mut fb = FuncBuilder::internal("a", &[I64], I64);
        let b = fb.block();
        let r = fb.local(I64);
        fb.assign(b, r, bin(BinOp::Add, copy_local(fb.param(0)), int(1, I64)));
        fb.ret(b, copy_local(r));
        pb.add(fb.finish())
    };
    let b_fn = {
        let mut fb = FuncBuilder::internal("b", &[], I64);
        let b = fb.block();
        filler(&mut fb, b, 59);
        let r = fb.local(I64);
        let b = fb.call(b, Callee::Func(a), vec![int(1, I64)], Some(r));
        fb.ret(b, copy_local(r));
        pb.add(fb.finish())
    };
    let vtable = pb.stat_with(&[0; 8], 8, vec![(0, Const::Func(a))]);
    let c = {
        let mut fb = FuncBuilder::internal("c", &[], Ptr);
        let b = fb.block();
        filler(&mut fb, b, 60);
        let r = fb.local(I64);
        let b = fb.call(b, Callee::Func(b_fn), vec![], Some(r));
        fb.ret(b, Operand::Const(Const::Static(vtable), Ptr));
        pb.add(fb.finish())
    };
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    filler(&mut fb, b, 58);
    let (p, r, v) = (fb.local(Ptr), fb.local(I64), fb.local(Ptr));
    let b = fb.call(b, Callee::Func(c), vec![], Some(p));
    let b = fb.call(b, Callee::Func(a), vec![int(2, I64)], Some(r));
    fb.assign(
        b,
        v,
        Rvalue::Use(Operand::Const(Const::Static(vtable), Ptr)),
    );
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// `a` and `b` in unit 0, `c` in unit 1, main in unit 2.
const SPLIT: [usize; 4] = [0, 0, 1, 2];

#[test]
fn split_callers_first() {
    let p = program();
    let plan = plan(&p, 3);
    let defines: Vec<&[usize]> = plan.units.iter().map(|u| u.defines.as_slice()).collect();
    // None of them is small enough to join its caller's group (at most half a unit's share),
    // so each starts one, and the groups are cut callers first.
    assert_eq!(defines, [&[2, 3][..], &[1], &[0]]);
}

#[test]
fn cross_unit_imports_declarations_and_statics() {
    let p = program();
    let plan = plan_placed(&p, &SPLIT);
    // `a` is called from main's unit and sits in c's vtable; `b` is called from c's unit; `c`
    // from main's. main is exported anyway.
    assert_eq!(plan.shared.funcs, [true, true, true, false]);
    let c = &plan.units[1];
    assert_eq!(
        (c.imports.as_slice(), c.declares.as_slice()),
        (&[][..], &[0, 1][..])
    );
    // The vtable is defined once, by the first unit using it, and shared with main's unit.
    assert_eq!(
        (c.statics.as_slice(), c.static_imports.as_slice()),
        (&[0][..], &[][..])
    );
    assert_eq!(plan.shared.statics, [true]);
    // main's unit imports tiny `a` and the vtable, and declares `c` (too large to import).
    let main = &plan.units[2];
    assert_eq!(
        (main.imports.as_slice(), main.declares.as_slice()),
        (&[0][..], &[2][..])
    );
    assert_eq!(
        (main.statics.as_slice(), main.static_imports.as_slice()),
        (&[][..], &[0][..])
    );
    assert!(plan.units[0].declares.is_empty() && plan.units[0].statics.is_empty());
}

/// A huge caller imports only tiny callees (`TINY_IMPORT_WEIGHT`): main, past the caller limit,
/// takes `a` (2) and only declares `b` (grown past it too). Left as a call, glue that small kept
/// LLVM from removing a large `main`'s boxes of `any` values (bench/proxy/member_call_route ran
/// 2.5 times the instructions).
#[test]
fn huge_callers_import_only_tiny_callees() {
    let mut p = program();
    // `b` and main grow past the import limit; main still calls tiny `a`.
    for f in [1, 3] {
        let func = &mut p.funcs[f];
        let x = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(I64, None));
        for i in 0..5_000 {
            func.blocks[0]
                .stmts
                .push(Stmt::Assign(Place::local(x), Rvalue::Use(int(i, I64))));
        }
    }
    let plan = plan_placed(&p, &SPLIT);
    let main = &plan.units[2];
    assert_eq!(
        (main.imports.as_slice(), main.declares.as_slice()),
        (&[0][..], &[2][..])
    );
}

/// An `@inline` function is imported into every unit that calls it, a huge caller's too: the
/// marker asks for its body at every call (#3097: `heapAlloc` in a large `main`).
#[test]
fn huge_callers_import_inline_functions() {
    let mut p = program();
    p.funcs[0].inline = Inline::Always;
    let func = &mut p.funcs[3];
    let x = Local(func.locals.len() as u32);
    func.locals.push(LocalDecl::new(I64, None));
    for i in 0..5_000 {
        func.blocks[0]
            .stmts
            .push(Stmt::Assign(Place::local(x), Rvalue::Use(int(i, I64))));
    }
    let plan = plan_placed(&p, &SPLIT);
    let main = &plan.units[2];
    assert_eq!(
        (main.imports.as_slice(), main.declares.as_slice()),
        (&[0][..], &[2][..])
    );
}

/// An `@inline` callee is imported however large it is, with the `@inline` callees of the bodies
/// imported: c's unit takes `b` (62, past the import limit) and the `a` it calls.
#[test]
fn inline_functions_are_imported_with_their_inline_callees() {
    let mut p = program();
    p.funcs[0].inline = Inline::Always;
    p.funcs[1].inline = Inline::Always;
    let plan = plan_placed(&p, &[0, 1, 2, 2]);
    // `a` in unit 0, `b` in 1, `c` and main in 2: c calls `b`, whose body calls `a`.
    let c = &plan.units[2];
    assert_eq!(c.imports, [0, 1]);
    // Without the markers, `b` is too large to import and `a` only main's.
    let plain = plan_placed(&program(), &[0, 1, 2, 2]);
    assert_eq!(plain.units[2].imports, [0]);
}

/// An imported function (vir.rs invariant 11) is defined by no unit, never copied in for
/// inlining, and declared `hidden` by every unit that refers to it; so is it in one module.
#[test]
fn imported_functions_are_declared_never_defined() {
    let mut p = program();
    // `a`, kept with its body (for VIR inlining only): tiny, so it would otherwise be imported.
    p.funcs[0].linkage = Linkage::Import;
    let plan = plan_placed(&p, &SPLIT);
    assert!(plan
        .units
        .iter()
        .all(|u| !u.defines.contains(&0) && !u.imports.contains(&0)));
    // `b` (unit 0) calls it, main (unit 2) calls it, c's vtable (defined by unit 1) holds it.
    for u in &plan.units {
        assert!(u.declares.contains(&0), "{u:?}");
    }
    let ir = crate::emit_ir(&p, "x86_64-unknown-linux-gnu").unwrap();
    assert!(ir.contains("declare hidden i64 @\"a\"(i64)"), "{ir}");
    assert!(
        !ir.contains("define internal i64 @\"a\"(") && !ir.contains("@\"a\"(i64 %p0)"),
        "{ir}"
    );
    // A declaration without blocks too.
    p.funcs[0].blocks.clear();
    velt_vir::verify(&p).unwrap();
    let ir = crate::emit_ir(&p, "x86_64-unknown-linux-gnu").unwrap();
    assert!(ir.contains("declare hidden i64 @\"a\"(i64)"), "{ir}");
}

/// `n` internal functions of 1 000 statements each (weight 1 001).
fn sized(n: usize) -> Program {
    sized_with_executor(n, 0)
}

/// [`sized`], the last `executor` of the functions of the executor's.
fn sized_with_executor(n: usize, executor: usize) -> Program {
    let mut pb = ProgramBuilder::new();
    for i in 0..n {
        let name = match i < n - executor {
            true => format!("f{i}"),
            false => format!("_V3stdP4langP5hooksP11sched__wakeN2f{i}"),
        };
        let mut fb = FuncBuilder::internal(&name, &[], Unit);
        let b = fb.block();
        let x = fb.local(I64);
        for k in 0..1_000 {
            fb.assign(b, x, Rvalue::Use(int(k, I64)));
        }
        fb.ret(b, Operand::Const(Const::Unit, Unit));
        pb.add(fb.finish());
    }
    pb.finish()
}

#[test]
fn unit_count_from_size_unless_requested() {
    let p = program();
    assert_eq!(unit_count(&p, None), 1);
    assert_eq!(unit_count(&p, Some(0)), 1);
    assert_eq!(unit_count(&p, Some(3)), 3);
    // Never more units than functions.
    assert_eq!(unit_count(&p, Some(64)), 4);
    assert_eq!(plan(&p, 64).units.len(), 4);
    // One unit below 80 000 statements, by content from there on; a request overrides it.
    assert_eq!(unit_count(&sized(79), None), 1);
    assert_eq!(unit_count(&sized(80), None), 4);
    assert!(!by_content(&sized(79)));
    assert!(by_content(&sized(80)));
    assert_eq!(unit_count(&sized(200), None), 4);
    assert_eq!(unit_count(&sized(200), Some(1)), 1);
    assert_eq!(unit_count(&sized(200), Some(12)), 12);
}

/// A small program with the executor is one unit and two of the executor's; its calls of the
/// executor's small functions have the bodies at hand. Without it, with little of it or large, it
/// isn't.
#[test]
fn the_executor_of_a_small_program_has_units_of_its_own() {
    let p = sized_with_executor(40, 20);
    assert!(executor_apart(&p));
    assert_eq!(unit_count(&p, None), 3);
    assert_eq!(unit_count(&p, Some(1)), 1);
    let units = plan_executor(&p).units;
    let defines: Vec<Vec<usize>> = units.into_iter().map(|u| u.defines).collect();
    assert_eq!(defines.len(), 3);
    assert_eq!(defines[0], (0..20).collect::<Vec<_>>());
    assert!(defines[1..].iter().all(|d| d.len() >= 5), "{defines:?}");
    let mut executor = defines[1..].concat();
    executor.sort_unstable();
    assert_eq!(executor, (20..40).collect::<Vec<_>>());
    for (n, executor) in [(40, 0), (40, 15), (80, 30)] {
        let p = sized_with_executor(n, executor);
        assert!(!executor_apart(&p), "{executor} of {n}");
    }

    let mut pb = ProgramBuilder::new();
    let sized = |pb: &mut ProgramBuilder, name: &str, statements: i128| {
        let mut fb = FuncBuilder::internal(name, &[], Unit);
        let b = fb.block();
        let x = fb.local(I64);
        for k in 0..statements {
            fb.assign(b, x, Rvalue::Use(int(k, I64)));
        }
        fb.ret(b, Operand::Const(Const::Unit, Unit));
        pb.add(fb.finish())
    };
    let small = sized(&mut pb, "_V3stdP4langP5hooksP11sched__wakeN4push", 300);
    let large = sized(&mut pb, "_V3stdP4langP5hooksP10sched__runN3run", 500);
    let mut fb = FuncBuilder::new("velt_main", &[], Unit, Linkage::Export);
    let b = fb.block();
    let b = fb.call(b, Callee::Func(small), vec![], None);
    let b = fb.call(b, Callee::Func(large), vec![], None);
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    pb.add(fb.finish());
    let plan = plan_executor(&pb.finish());
    assert_eq!(plan.units[0].defines, [2]);
    assert_eq!(plan.units[0].imports, [0]);
    assert_eq!(plan.units[0].declares, [1]);
    assert!(plan.units[1..].iter().all(|u| u.imports.is_empty()));
}

/// Large programs get units of at most 200,000 statements, at most 16; up to 4 units of that,
/// the count is as for any program.
#[test]
fn large_programs_get_bounded_units() {
    assert_eq!(count_for(79_999), 1);
    assert_eq!(count_for(80_000), 4);
    assert_eq!(count_for(800_000), 4);
    assert_eq!(count_for(800_001), 5);
    assert_eq!(count_for(2_000_000), 10);
    assert_eq!(count_for(3_200_000), 16);
    assert_eq!(count_for(9_000_000), 16);
}

#[test]
fn unit_modules_link_across_units() {
    let p = program();
    let plan = plan_placed(&p, &SPLIT);
    let target = normalize("x86_64-unknown-linux-gnu").unwrap();
    let ir: Vec<String> = plan
        .units
        .iter()
        .map(|u| emit_unit(&p, &target, true, u, &plan.shared).unwrap())
        .collect();
    let has = |i: usize, needle: &str| {
        assert!(
            ir[i].contains(needle),
            "unit {i}: missing `{needle}` in\n{}",
            ir[i]
        );
    };
    has(0, "define hidden i64 @\"a\"(");
    has(0, "define hidden i64 @\"b\"(");
    has(1, "declare hidden i64 @\"a\"(i64)");
    has(1, "declare hidden i64 @\"b\"()");
    has(1, "define hidden ptr @\"c\"(");
    let vtable = super::static_name(&p, 0);
    has(
        1,
        &format!("{vtable} = hidden constant <{{ ptr }}> <{{ ptr @\"a\" }}>"),
    );
    has(2, "define available_externally hidden i64 @\"a\"(");
    has(2, "declare hidden ptr @\"c\"()");
    has(2, "define dso_local i32 @\"velt_main\"(");
    has(
        2,
        &format!(
            "{vtable} = available_externally hidden constant <{{ ptr }}> \
             <{{ ptr @\"a\" }}>"
        ),
    );
    assert!(
        !ir[0].contains(&format!("{vtable} =")),
        "the first unit does not use the vtable"
    );

    // One unit with everything is the whole-program module.
    let whole = Unit {
        defines: (0..p.funcs.len()).collect(),
        statics: (0..p.statics.len()).collect(),
        ..Unit::default()
    };
    let ir = emit_unit(&p, &target, true, &whole, &Default::default()).unwrap();
    assert!(ir.contains("define internal i64 @\"a\"("));
    assert!(ir.contains(&format!("{vtable} = private constant")));
    assert!(!ir.contains("hidden") && !ir.contains("declare i64"));
}

/// Functions put away once the units are planned (`emit_objects_packing`): every unit's text is what it
/// is of the whole program, and the program stays put away.
#[test]
fn units_of_a_packed_program_are_the_same() {
    let mut p = program();
    let plan = plan_placed(&p, &SPLIT);
    let caps = crate::inlining::Caps::of_units(&p, &plan.shared.funcs);
    let target = normalize("x86_64-unknown-linux-gnu").unwrap();
    let texts = |p: &Program| -> Vec<String> {
        let of = |u| crate::module::emit_unit_capped(p, &target, true, u, &plan.shared, &caps);
        plan.units.iter().map(|u| of(u).unwrap()).collect()
    };
    let whole = texts(&p);
    let told = std::cell::Cell::new(0);
    let give_back = || told.set(told.get() + 1);
    let packed = crate::Program::Packing(&mut p, &give_back).pack();
    assert_eq!(told.get(), 1);
    assert!(packed.funcs.iter().all(Function::is_packed));
    assert_eq!(texts(packed), whole);
    assert!(packed.funcs.iter().all(Function::is_packed));
}

/// An exported function used from another unit is declared `dso_local` (a direct call, no GOT)
/// but not `hidden`: the entry object calls `velt_main` by name.
#[test]
fn exported_functions_are_declared_dso_local() {
    let mut p = program();
    p.funcs[2].linkage = Linkage::Export;
    p.funcs[2].symbol = "velt_exported".into();
    let plan = plan_placed(&p, &SPLIT);
    let target = normalize("x86_64-unknown-linux-gnu").unwrap();
    let main = emit_unit(&p, &target, true, &plan.units[2], &plan.shared).unwrap();
    assert!(
        main.contains("declare dso_local ptr @\"velt_exported\"()"),
        "{main}"
    );
    let first = emit_unit(&p, &target, true, &plan.units[1], &plan.shared).unwrap();
    assert!(
        first.contains("define dso_local ptr @\"velt_exported\"("),
        "{first}"
    );
    let all: String = plan
        .units
        .iter()
        .map(|u| emit_unit(&p, &target, true, u, &plan.shared).unwrap())
        .collect();
    for symbol in ["velt_exported", "velt_main"] {
        assert!(
            !all.contains(&format!("hidden ptr @\"{symbol}\"("))
                && !all.contains(&format!("hidden i32 @\"{symbol}\"(")),
            "{symbol} must keep default visibility"
        );
    }
}

/// An `Export` static (vir.rs invariant 13) that no function of the program names, because the
/// code using it is another object's (a std cache function), is still defined: by unit 0, with
/// the static its relocation points at, and the function it names is declared there and shared.
#[test]
fn exported_statics_no_body_reaches_are_defined() {
    let mut p = program();
    let a = FuncId(0);
    let target = p.statics.len() as u32;
    p.statics.push(StaticData {
        bytes: vec![0; 16],
        align: 8,
        relocs: vec![
            (0, Const::Func(a)),
            (8, Const::Static(StaticId(target + 1))),
        ],
        symbol: Some("_Vsdesc".into()),
        linkage: Linkage::Export,
        ..Default::default()
    });
    p.statics.push(StaticData {
        bytes: b"name".to_vec(),
        align: 1,
        symbol: Some("_Vsname".into()),
        linkage: Linkage::Export,
        ..Default::default()
    });
    velt_vir::verify(&p).unwrap();
    // `a` is in unit 0 here; place it in unit 1 so unit 0 must declare it.
    let plan = plan_placed(&p, &[1, 1, 1, 2]);
    let (desc, name) = (target as usize, target as usize + 1);
    let owners: Vec<usize> = (plan.units.iter().enumerate())
        .filter(|(_, u)| u.statics.contains(&desc))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(owners, [0], "{:?}", plan.units);
    assert!(plan.units[0].statics.contains(&name));
    assert!(plan.units[0].declares.contains(&0), "{:?}", plan.units[0]);
    assert!(
        plan.shared.funcs[0],
        "`a` is called from another unit's static"
    );
    let triple = normalize("x86_64-unknown-linux-gnu").unwrap();
    let ir = emit_unit(&p, &triple, true, &plan.units[0], &plan.shared).unwrap();
    assert!(ir.contains("@\"_Vsdesc\" = hidden"), "{ir}");
    assert!(ir.contains("@\"_Vsname\" = hidden"), "{ir}");
}

/// Plain constant bytes (a string) used by two units are defined `private` by each, so whether
/// another unit uses them changes nothing in a unit's module; a static with relocations (a
/// vtable) keeps one copy, `hidden`, that the other units copy in. With one copy of the string, a
/// library unit's copy became `hidden` once the program's own code used it too, and that unit
/// recompiled (#2943).
#[test]
fn plain_bytes_are_defined_by_every_unit_that_uses_them() {
    let mut pb = ProgramBuilder::new();
    let text = pb.stat_with(b"held", 1, vec![]);
    let reader = |pb: &mut ProgramBuilder, name: &str, export: bool| {
        let mut fb = match export {
            true => FuncBuilder::export(name, &[], Ptr),
            false => FuncBuilder::internal(name, &[], Ptr),
        };
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Static(text), Ptr));
        pb.add(fb.finish())
    };
    reader(&mut pb, "lib", false);
    reader(&mut pb, "velt_main", true);
    let mut p = pb.finish();
    p.statics[0].address_free = true;
    let alone = plan_placed(&p, &[0, 0]);
    let split = plan_placed(&p, &[0, 1]);
    assert_eq!(split.shared.statics, [false]);
    for unit in &split.units {
        assert_eq!(
            (unit.statics.as_slice(), unit.static_imports.as_slice()),
            (&[0][..], &[][..])
        );
    }
    let target = normalize("x86_64-unknown-linux-gnu").unwrap();
    let ir = |plan: &crate::units::Plan| emit_unit(&p, &target, true, &plan.units[0], &plan.shared);
    let line = |ir: String| {
        ir.lines()
            .find(|l| l.contains("c\"held\""))
            .map(str::to_owned)
            .unwrap()
    };
    assert_eq!(line(ir(&alone).unwrap()), line(ir(&split).unwrap()));
    assert!(line(ir(&split).unwrap()).contains("= private unnamed_addr constant"));

    // Bytes whose address may mean something (a symbol's record): one copy, though nothing else
    // in the static says so.
    p.statics[0].address_free = false;
    let split = plan_placed(&p, &[0, 1]);
    assert_eq!(split.shared.statics, [true]);
    let copies: Vec<_> = (split.units.iter())
        .map(|u| (u.statics.len(), u.static_imports.len()))
        .collect();
    assert_eq!(copies, [(1, 0), (0, 1)]);
}
