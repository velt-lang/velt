//! Unit tests for switches that load their result, run in the interpreter before and after.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Program;

/// `main(c)`: a switch on `c as from` of `cases` (a value and what it gives), `default` if none,
/// the result of type `ty` set in a local and returned as a `u64`; or, with `direct`, each arm
/// returns its value (`ty` is `u64` then). `after` may add to the block after the switch.
fn program(
    (from, ty): (Ty, Ty),
    cases: &[(i128, Const)],
    default: Const,
    direct: bool,
    tests_it: bool,
) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("main", &[Ty::U64], Ty::U64);
    let (v, x, out) = (fb.local(from), fb.local(ty), fb.local(Ty::U64));
    let c = fb.local(Ty::Bool);
    let b0 = fb.block();
    let arms: Vec<BlockId> = (0..=cases.len()).map(|_| fb.block()).collect();
    let [join, yes, no] = [(); 3].map(|_| fb.block());
    fb.assign(b0, v, Rvalue::Cast(copy_local(fb.param(0)), from));
    fb.goto(b0, arms[0]);
    for (i, &b) in arms.iter().enumerate() {
        let value = Operand::Const(cases.get(i).map_or(default.clone(), |c| c.1.clone()), ty);
        if direct {
            fb.ret(b, value);
        } else {
            fb.assign(b, x, Rvalue::Use(value));
            fb.goto(b, join);
        }
    }
    if ty == Ty::F64 {
        let scaled = fb.local(ty);
        let hundred = Operand::Const(Const::Float(100.0), ty);
        fb.assign(join, scaled, bin(BinOp::Mul, copy_local(x), hundred));
        fb.assign(join, out, Rvalue::Cast(copy_local(scaled), Ty::U64));
    } else {
        fb.assign(join, out, Rvalue::Cast(copy_local(x), Ty::U64));
    }
    if tests_it {
        fb.assign(join, c, bin(BinOp::Eq, copy_local(x), int(2, ty)));
        fb.branch(join, c, yes, no);
    } else {
        fb.goto(join, no);
    }
    fb.ret(yes, int(77, Ty::U64));
    fb.ret(no, copy_local(out));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let f = p.funcs.last_mut().expect("main");
    f.blocks[b0.0 as usize].term = Terminator::Switch {
        value: copy_local(v),
        cases: cases
            .iter()
            .map(|c| c.0)
            .zip(arms.iter().copied())
            .collect(),
        default: arms[cases.len()],
    };
    assert_valid(&p);
    p
}

fn optimize(p: &mut Program) -> bool {
    let mut tables = Tables::default();
    let main = p.funcs.len() - 1;
    let changed = run(&mut p.funcs[main], &mut p.statics, &mut tables);
    assert_valid(p);
    changed
}

fn call(p: &Program, c: i128) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp.call_symbol("main", &[c as u64]).expect("main runs")
}

fn switches(p: &Program) -> usize {
    (p.funcs.iter().flat_map(|f| &f.blocks))
        .filter(|b| matches!(b.term, Terminator::Switch { .. }))
        .count()
}

fn ints(cases: &[(i128, i128)]) -> Vec<(i128, Const)> {
    cases.iter().map(|&(k, v)| (k, Const::Int(v))).collect()
}

const LETTERS: [(i128, i128); 6] = [(65, 0), (97, 0), (67, 1), (99, 1), (71, 2), (103, 2)];

/// Every value from 70 below the least case to 70 above the greatest, and the ends of 64 bits.
fn inputs(cases: &[(i128, Const)]) -> Vec<i128> {
    let low = cases.iter().map(|c| c.0).min().expect("a case");
    let high = cases.iter().map(|c| c.0).max().expect("a case");
    let ends = [i64::MIN as i128, i64::MAX as i128, u64::MAX as i128, 0];
    (low - 70..high + 70).chain(ends).collect()
}

fn same_with_a_table(tys: (Ty, Ty), cases: &[(i128, Const)], default: Const, direct: bool) {
    let mut p = program(tys, cases, default, direct, false);
    let before: Vec<u64> = (inputs(cases).iter()).map(|&c| call(&p, c)).collect();
    assert!(optimize(&mut p), "{tys:?} {cases:?}");
    assert_eq!(switches(&p), 0);
    assert_eq!(p.statics.len(), 1);
    for (c, before) in inputs(cases).into_iter().zip(before) {
        assert_eq!(call(&p, c), before, "{tys:?} {c}");
    }
}

#[test]
fn a_switch_of_constants_loads_them() {
    for from in [Ty::I64, Ty::U64, Ty::I32, Ty::U32, Ty::U8, Ty::I16] {
        for ty in [Ty::I64, Ty::U8, Ty::I32, Ty::U16] {
            same_with_a_table((from, ty), &ints(&LETTERS), Const::Int(3), false);
        }
    }
    same_with_a_table((Ty::I64, Ty::U64), &ints(&LETTERS), Const::Int(3), true);
}

#[test]
fn negative_cases_and_floats() {
    let cases = ints(&[(-3, 5), (-1, 9), (0, -7), (2, 5)]);
    for from in [Ty::I64, Ty::I32, Ty::I16, Ty::I8] {
        same_with_a_table((from, Ty::I64), &cases, Const::Int(-1), false);
    }
    let floats: Vec<(i128, Const)> = ([(1, 0.5), (2, 1.25), (3, 2.0), (4, 0.5)].into_iter())
        .map(|(k, v)| (k, Const::Float(v)))
        .collect();
    same_with_a_table((Ty::U32, Ty::F64), &floats, Const::Float(7.75), false);
}

#[test]
fn equal_tables_are_one_static() {
    let mut p = program(
        (Ty::I64, Ty::I64),
        &ints(&LETTERS),
        Const::Int(3),
        false,
        false,
    );
    let mut tables = Tables::default();
    let mut twin = p.funcs[0].clone();
    assert!(run(&mut p.funcs[0], &mut p.statics, &mut tables));
    assert!(run(&mut twin, &mut p.statics, &mut tables));
    assert_eq!(p.statics.len(), 1);
}

#[test]
fn switches_better_left_alone() {
    let tys = (Ty::I64, Ty::I64);
    let left = |cases: &[(i128, i128)], tests_it: bool| {
        let mut p = program(tys, &ints(cases), Const::Int(3), false, tests_it);
        assert!(!optimize(&mut p), "{cases:?}");
        assert!(p.statics.is_empty());
    };
    left(&LETTERS[..3], false); // few cases
    left(&[(1, 5), (2, 6), (3, 5), (4, 6)], false); // two values
    left(&[(1, 5), (2, 6), (3, 7), (4, 8)], false); // case + 4
    left(&[(1, 5), (2, 9), (3, 7), (400, 8)], false); // far apart
    left(&LETTERS, true); // the result is tested
    let mut p = program(tys, &ints(&LETTERS), Const::Int(3), false, false);
    // An arm that does something else, and a default that does where the cases have gaps.
    for arm in [1, 1 + LETTERS.len()] {
        let mut q = p.clone();
        let out = Local(3);
        let more = Stmt::Assign(Place::local(out), Rvalue::Use(int(1, Ty::U64)));
        q.funcs[0].blocks[arm].stmts.push(more);
        assert!(!optimize(&mut q), "block {arm}");
    }
    assert!(optimize(&mut p));
}
