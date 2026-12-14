//! The exceptions' personality across codegen units (#4905): one definition in a program, so
//! every frame's unwind information names the symbol. With a copy in each unit, a large macOS
//! program didn't link with lld ("too many personalities (4) for compact unwind").

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::module::emit_unit;
use crate::target::normalize;
use crate::units::{Shared, Unit};

/// `g`, then `pad0` to `pad3`, each calling `g` with an unwind edge to a cleanup pad ending in
/// `velt_eh_resume`, then `velt_main`: functions 0 to 5.
fn padded() -> Program {
    let mut pb = ProgramBuilder::new();
    let resume = pb.ext(velt_vir::eh::RESUME, &[], Unit, true);
    let mut fb = FuncBuilder::internal("g", &[], Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    let g = pb.add(fb.finish());
    for k in 0..4 {
        let mut fb = FuncBuilder::internal(&format!("pad{k}"), &[], Unit);
        let (entry, done, pad, dead) = (fb.block(), fb.block(), fb.block(), fb.block());
        let call = |callee, next, unwind| Terminator::Call {
            callee,
            args: vec![],
            dest: None,
            next,
            unwind,
        };
        fb.term(entry, call(Callee::Func(g), done, Some(pad)));
        fb.ret(done, Operand::Const(Const::Unit, Unit));
        fb.term(pad, call(Callee::Extern(resume), dead, None));
        fb.term(dead, Terminator::Unreachable);
        pb.add(fb.finish());
    }
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// Each padded function in a unit of its own, `velt_main` with the last; `g` in the first.
fn units() -> (Vec<Unit>, Shared) {
    let unit = |defines: Vec<usize>, declares: Vec<usize>| Unit {
        defines,
        declares,
        ..Unit::default()
    };
    let units = vec![
        unit(vec![0, 1], vec![]),
        unit(vec![2], vec![0]),
        unit(vec![3], vec![0]),
        unit(vec![4, 5], vec![0]),
    ];
    let shared = Shared {
        funcs: vec![true, false, false, false, false, false],
        ..Shared::default()
    };
    (units, shared)
}

const DEFINED: &str = "define hidden i32 @velt_eh_personality(";
const DECLARED: &str = "declare hidden i32 @velt_eh_personality(";
const COPIED: &str = "define linkonce_odr hidden i32 @velt_eh_personality(";

/// The unit of `velt_main` defines the personality, and only it; the others declare it.
#[test]
fn the_personality_is_defined_once_across_units() {
    let p = padded();
    let (units, shared) = units();
    for triple in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
        let target = normalize(triple).unwrap();
        let ir: Vec<String> = (units.iter())
            .map(|u| emit_unit(&p, &target, true, u, &shared).unwrap())
            .collect();
        let defined = ir.iter().filter(|m| m.contains(DEFINED)).count();
        assert_eq!(defined, 1, "{triple}: {defined} definitions");
        assert!(
            ir[3].contains(DEFINED),
            "{triple}: velt_main's unit:\n{}",
            ir[3]
        );
        for (i, m) in ir.iter().enumerate().take(3) {
            assert!(m.contains(DECLARED), "{triple}: unit {i}:\n{m}");
            assert!(!m.contains(COPIED), "{triple}: unit {i} has a copy:\n{m}");
            assert!(
                m.contains("personality ptr @velt_eh_personality"),
                "{triple}: unit {i} has a pad:\n{m}"
            );
        }
    }
}

/// An object that only imports `velt_main` (a prebuilt std object) has no unit that defines the
/// personality for it: each of its units keeps a copy.
#[test]
fn an_object_importing_velt_main_keeps_a_copy_per_unit() {
    let mut p = padded();
    p.funcs[5].linkage = Linkage::Import;
    let (mut units, shared) = units();
    units[3].defines = vec![4];
    units[3].declares = vec![0, 5];
    let target = normalize("aarch64-apple-darwin").unwrap();
    for (i, u) in units.iter().enumerate() {
        let m = emit_unit(&p, &target, true, u, &shared).unwrap();
        assert!(m.contains(COPIED), "unit {i}:\n{m}");
        assert!(!m.contains(DECLARED), "unit {i}:\n{m}");
    }
}

/// An object the std cache serves to release builds (`crate::emit_served_object`) declares the
/// personality, which the program's unit of `velt_main` defines; as any other object importing
/// `velt_main`, it would keep a copy.
#[test]
fn a_served_object_declares_the_personality() {
    let mut p = padded();
    p.funcs[5].linkage = Linkage::Import;
    let target = normalize("aarch64-apple-darwin").unwrap();
    let served = crate::module::emit_module_as(&p, &target, true, true).unwrap();
    assert!(served.contains(DECLARED), "{served}");
    assert!(
        !served.contains(COPIED) && !served.contains(DEFINED),
        "{served}"
    );
    let other = crate::module::emit_module_as(&p, &target, true, false).unwrap();
    assert!(other.contains(COPIED), "{other}");
}

/// A program without pads that links std cache objects (functions it imports) defines the
/// personality in the unit of `velt_main`: a served object may declare it, compiled for a
/// program with pads under the same key (#4951). Without imports, nothing names it.
#[test]
fn a_program_importing_functions_defines_the_personality_without_pads() {
    // `velt_main`, calling the imported `_V3stdN1f` where `imports`, else returning at once.
    let program = |imports: bool| {
        let mut pb = ProgramBuilder::new();
        let mut fb = FuncBuilder::export("velt_main", &[], I32);
        let (b, done) = (fb.block(), fb.block());
        if imports {
            let f = FuncBuilder::new("_V3stdN1f", &[], Unit, Linkage::Import).finish();
            let served = pb.add(f);
            let call = Terminator::Call {
                callee: Callee::Func(served),
                args: vec![],
                dest: None,
                next: done,
                unwind: None,
            };
            fb.term(b, call);
        } else {
            fb.goto(b, done);
        }
        fb.ret(done, int(0, I32));
        pb.add(fb.finish());
        pb.finish()
    };
    for triple in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
        let target = normalize(triple).unwrap();
        let m = crate::module::emit_module(&program(true), &target, true).unwrap();
        assert!(m.contains(DEFINED), "{triple}:\n{m}");
        let m = crate::module::emit_module(&program(false), &target, true).unwrap();
        assert!(!m.contains("velt_eh_personality"), "{triple}:\n{m}");
    }
}
