//! Where the hash of a literal is worked out, and that it is std's (std/lang/hooks/str_key.test.velt
//! pins the same values; `lang/literal_key_hash` compares the two in a program).

use super::*;
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Proj;

#[test]
fn the_hash_is_std_s() {
    for (text, want) in [
        ("", 0x7acd_bb98_b134_4213),
        ("a", 0x27a0_2e16_8da2_1aa0),
        ("key", 0xed53_c5dc_3770_66b1),
        ("abcdefgh", 0xc7df_49b8_2f67_aa3c),
        ("abcdefghi", 0xc947_8ec0_7eaa_cb3e),
        ("héllo wörld, longer than eight", 0xfffa_3726_e60e_c825),
        ("日本語", 0x3b6b_36f8_8afe_85b6),
    ] {
        assert_eq!(hash(text.as_bytes()), want, "{text}");
    }
}

/// What else the program does with the key.
#[derive(Clone, Copy, PartialEq)]
enum Also {
    Nothing,
    /// Gives it up in the way lowering does: `strDrop`, then zeroes.
    Drop,
    /// Hands its address to a function that may write it.
    Hand,
    /// Writes another text to it on one way.
    Other,
    /// Writes one word of it.
    Word,
}

/// `f(c) -> u64`: the hash of a local string that holds a literal, and `also`.
fn program(also: Also) -> Program {
    let mut pb = ProgramBuilder::new();
    let write = pb.ext("velt_test_write", &[Ty::Ptr], Ty::Unit, false);
    let drop = pb.ext("velt_hook_str_drop", &[Ty::Ptr], Ty::Unit, false);
    let symbol = velt_vir::mangle::mangle(velt_vir::math::STR_HASH);
    let mut fb = FuncBuilder::internal(&symbol, &[Ty::Ptr], Ty::U64);
    let b = fb.block();
    fb.ret(b, int(1, Ty::U64));
    let hash = pb.add(fb.finish());
    let texts = ["key", "other"].map(|t| pb.stat(t.as_bytes(), 1));
    let mut fb = FuncBuilder::export("f", &[Ty::Bool], Ty::U64);
    let (k, at, h) = (
        fb.local(Ty::Agg(STR_AGG)),
        fb.local(Ty::Ptr),
        fb.local(Ty::U64),
    );
    let mut b = fb.block();
    let ats = texts.map(|t| {
        let at = fb.local(Ty::U64);
        let text = Operand::Const(Const::Static(t), Ty::Ptr);
        fb.assign(b, at, Rvalue::Cast(text, Ty::U64));
        at
    });
    let words = |i: usize, len: i128| {
        let words = vec![
            copy_local(ats[i]),
            int(len << 32 | len, Ty::U64),
            int(0, Ty::U64),
        ];
        Rvalue::Aggregate(STR_AGG, words)
    };
    fb.assign(b, k, words(0, 3));
    fb.assign(b, at, Rvalue::AddrOf(Place::local(k)));
    let field = |i: u32| Place {
        local: k,
        proj: [Proj::Field(i)].into(),
    };
    match also {
        Also::Hand => b = fb.call(b, Callee::Extern(write), vec![copy_local(at)], None),
        Also::Word => fb.push(b, Stmt::Assign(field(1), Rvalue::Use(int(1, Ty::U64)))),
        Also::Other => {
            let (one, next) = (fb.block(), fb.block());
            fb.branch(b, fb.param(0), one, next);
            fb.assign(one, k, words(1, 5));
            fb.goto(one, next);
            b = next;
        }
        Also::Nothing | Also::Drop => {}
    }
    b = fb.call(b, Callee::Func(hash), vec![copy_local(at)], Some(h));
    if also == Also::Drop {
        b = fb.call(b, Callee::Extern(drop), vec![copy_local(at)], None);
        for i in 0..3 {
            fb.push(b, Stmt::Assign(field(i), Rvalue::Use(int(0, Ty::U64))));
        }
    }
    fb.ret(b, copy_local(h));
    pb.add(fb.finish());
    pb.finish()
}

fn folds(also: Also) -> bool {
    let mut p = program(also);
    let hashes = Hashes::find(&p);
    let f = p.funcs.len() - 1;
    let changed = run(&hashes, &p.statics, &mut p.funcs[f]);
    assert_valid(&p);
    let calls = (p.funcs[f].blocks.iter()).any(|b| hashes.is_hash(&b.term));
    assert_eq!(changed, !calls);
    changed
}

#[test]
fn the_hash_of_a_local_that_holds_one_literal_is_a_number() {
    assert!(folds(Also::Nothing));
    assert!(folds(Also::Drop));
}

#[test]
fn a_string_that_may_be_another_is_hashed_as_it_runs() {
    assert!(!folds(Also::Hand));
    assert!(!folds(Also::Other));
    assert!(!folds(Also::Word));
}
