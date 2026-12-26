use rustc_hash::FxHashMap;
use velt_vir::vir::{Callee, Const, Function, Operand, Program, StaticData, StaticId, Ty};

use super::*;
use crate::testkit::builder::*;

/// `g(n, m)`, called by `one(…)` and `two(…)` with what `calls` says, and by `address` through its
/// address when `taken`.
fn program(calls: [[Operand; 2]; 2], taken: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut g = FuncBuilder::internal("g", &[Ty::F64, Ty::Bool], Ty::Unit);
    let b = g.block();
    g.ret(b, unit());
    let g = pb.add(g.finish());
    for (name, args) in ["one", "two"].into_iter().zip(calls) {
        let mut f = FuncBuilder::internal(name, &[], Ty::Unit);
        let b = f.block();
        let b = f.call(b, Callee::Func(g), args.to_vec(), None);
        f.ret(b, unit());
        pb.add(f.finish());
    }
    let mut p = pb.finish();
    if taken {
        // Through a table and one it leads to.
        for to in [Const::Static(StaticId(1)), Const::Func(g)] {
            p.statics.push(StaticData {
                bytes: vec![0; 8],
                align: 8,
                relocs: vec![(0, to)],
                ..Default::default()
            });
        }
        let mut f = FuncBuilder::internal("address", &[], Ty::Ptr);
        let b = f.block();
        f.ret(b, Operand::Const(Const::Static(StaticId(0)), Ty::Ptr));
        p.funcs.push(f.finish());
    }
    p
}

fn num(x: f64) -> Operand {
    float(x, Ty::F64)
}

fn unit() -> Operand {
    Operand::Const(Const::Unit, Ty::Unit)
}

fn said(funcs: &[Function], statics: &[StaticData], kept: &FxHashMap<&str, &[u8]>) -> Vec<u8> {
    {
        let funcs: Vec<&Function> = funcs.iter().collect();
        Passed::of(&funcs, statics, &KeptPasses::read(&funcs, kept)).said("g")
    }
}

/// What `g` is passed, first of all functions, then with each of the others kept: only its symbol and
/// what it passes is there then, and none of the statics only it names.
fn in_every_build(p: &Program) -> Vec<u8> {
    let whole = said(&p.funcs, &p.statics, &FxHashMap::default());
    for (i, f) in p.funcs.iter().enumerate().skip(1) {
        let mut funcs = p.funcs.clone();
        funcs[i].blocks.clear();
        let passes = passes(f, &p.funcs, &p.statics, |_| false);
        let kept = [(f.symbol.as_str(), passes.as_slice())];
        let statics = match f.symbol.as_str() {
            "address" => &[],
            _ => p.statics.as_slice(),
        };
        let now = said(&funcs, statics, &kept.into_iter().collect());
        assert_eq!(whole, now, "with `{}` kept", f.symbol);
    }
    whole
}

#[test]
fn a_kept_caller_passes_what_it_did() {
    let of = |a: f64, b: f64| {
        in_every_build(&program(
            [[num(a), boolean(true)], [num(b), boolean(true)]],
            false,
        ))
    };
    let both = of(3.0, 8.0);
    assert!(!both.is_empty());
    assert_eq!(both, of(8.0, 3.0));
    // Another bound, a number that isn't whole, a zero with a sign: each is another answer.
    let others = [of(3.0, 9.0), of(3.5, 8.0), of(-0.0, 8.0), of(0.0, 8.0)];
    for (i, other) in others.iter().enumerate() {
        assert_ne!(&both, other);
        assert!(!others[..i].contains(other));
    }
}

#[test]
fn an_unknown_argument_says_nothing_of_its_parameter() {
    let known = in_every_build(&program(
        [[num(3.0), boolean(true)], [num(3.0), boolean(true)]],
        false,
    ));
    let text = int(0, Ty::Ptr);
    let one = in_every_build(&program(
        [[num(3.0), boolean(true)], [text.clone(), boolean(true)]],
        false,
    ));
    assert!(!one.is_empty() && one != known);
    let none = program([[text.clone(), text.clone()], [text.clone(), text]], false);
    assert!(in_every_build(&none).is_empty());
}

#[test]
fn a_function_whose_address_is_taken_is_passed_anything() {
    let calls = || [[num(3.0), boolean(true)], [num(3.0), boolean(true)]];
    assert!(!in_every_build(&program(calls(), false)).is_empty());
    assert!(in_every_build(&program(calls(), true)).is_empty());
}

/// A table the program makes whoever is kept says itself what is in it.
#[test]
fn what_is_in_a_table_of_the_program_is_not_the_functions() {
    let p = program([[num(3.0), boolean(true)], [num(3.0), boolean(true)]], true);
    let f = p.funcs.last().expect("a function");
    let own = |made: u32| passes(f, &p.funcs, &p.statics, |s| s.0 == made);
    assert_eq!(own(0), own(1));
    assert_ne!(own(0), own(2));
}

/// Two functions of one symbol: a kept caller can't say which it calls.
#[test]
fn a_symbol_two_functions_have_says_nothing() {
    let mut p = program(
        [[num(3.0), boolean(true)], [num(3.0), boolean(true)]],
        false,
    );
    p.funcs.push(p.funcs[0].clone());
    let one = &p.funcs[1];
    assert_eq!(one.symbol, "one");
    let passes = passes(one, &p.funcs, &p.statics, |_| false);
    let kept = [(one.symbol.as_str(), passes.as_slice())];
    assert!(said(&p.funcs, &p.statics, &kept.into_iter().collect()).is_empty());
}
