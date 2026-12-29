//! Texts that say where in the source something is (vir `StaticData::position`) across
//! `DevSession::reload`: an edit that only moves them compiles nothing, and the running code
//! gives the new ones.

use velt_vir::vir::Changes;
use velt_vir::vir::Ty::*;

use super::jit::stub_symbols;
use super::*;
use crate::{DevSession, Reload};

/// `velt_main`, which gives the last byte of the text of a position plus its length word times
/// 1000, and `other`, which returns `other`. The texts are those of the versions so far, as a kept
/// lowering adds to its statics; the code names the last one's.
fn program(texts: &[&str], other: i64) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let mut object = StaticId(0);
    for text in texts {
        let bytes = pb.stat_with(text.as_bytes(), 1, vec![]);
        let mut words = [0u8; 24];
        words[8..16].copy_from_slice(&(text.len() as u64).to_le_bytes());
        object = pb.stat_with(&words, 8, vec![(0, Const::Static(bytes))]);
        let data = &mut pb.p.statics[object.0 as usize];
        (data.address_free, data.position) = (true, true);
    }
    let mut fb = FuncBuilder::internal("other", &[], I64);
    let b = fb.block();
    fb.term(b, Terminator::Return(int(other.into(), I64)));
    pb.add(fb.finish());
    let (mut fb, b) = main_fb();
    let (at, end, byte) = (fb.local(Ptr), fb.local(Ptr), fb.local(U8));
    let (len, sum, ret) = (fb.local(U64), fb.local(U64), fb.local(I32));
    let word = |i| copy_place(place(at, vec![Proj::Deref(Agg(STR_AGG)), Proj::Field(i)]));
    let named = Operand::Const(Const::Static(object), Ptr);
    fb.assign(b, at, Rvalue::Use(named));
    fb.assign(b, len, Rvalue::Use(word(1)));
    fb.assign(b, sum, Rvalue::Cast(word(0), U64));
    let past = Rvalue::Binary(BinOp::Add, copy_local(sum), copy_local(len));
    fb.assign(b, sum, past);
    let last = Rvalue::Binary(BinOp::Sub, copy_local(sum), int(1, U64));
    fb.assign(b, sum, last);
    fb.assign(b, end, Rvalue::Cast(copy_local(sum), Ptr));
    let last = copy_place(place(end, vec![Proj::Deref(U8)]));
    fb.assign(b, byte, Rvalue::Use(last));
    let thousands = Rvalue::Binary(BinOp::Mul, copy_local(len), int(1000, U64));
    fb.assign(b, len, thousands);
    fb.assign(b, sum, Rvalue::Cast(copy_local(byte), U64));
    let both = Rvalue::Binary(BinOp::Add, copy_local(sum), copy_local(len));
    fb.assign(b, sum, both);
    fb.assign(b, ret, Rvalue::Cast(copy_local(sum), I32));
    fb.term(b, Terminator::Return(copy_local(ret)));
    pb.add(fb.finish());
    pb.p
}

/// What `velt_main` gives for `text`.
fn shown(text: &str) -> i32 {
    text.len() as i32 * 1000 + i32::from(*text.as_bytes().last().expect("a text"))
}

#[test]
fn a_moved_position_is_written_into_the_running_code() {
    let mut session = DevSession::new(&stub_symbols());
    let main = session
        .load(&program(&["main.velt:9:1"], 1))
        .expect("load")
        .main();
    assert_eq!(main(), shown("main.velt:9:1"));
    for text in ["main.velt:10:2", "main.velt:9:3", "main.velt:9:4"] {
        let outcome = session.reload(&program(&[text], 1));
        assert_eq!(outcome, Ok(Reload::Swapped { functions: 0 }));
        assert_eq!(main(), shown(text));
    }
}

/// As `velt dev` reloads a warm version: the changed functions named, the running one kept.
#[test]
fn a_kept_version_writes_the_moved_positions_too() {
    let mut session = DevSession::new(&stub_symbols());
    let mut texts = vec!["main.velt:9:1"];
    let first = program(&texts, 1);
    let main = session.load(&first).expect("load").main();
    session.keep_running(&first);
    let mut last = first;
    // The position alone, then with an edit of another function, then the position again.
    for (text, other, functions) in [
        ("main.velt:10:2", 1, 0),
        ("main.velt:11:3", 2, 1),
        ("main.velt:9:4", 2, 0),
    ] {
        texts.push(text);
        let next = program(&texts, other);
        let changed = Changes::between(&last, &next, &[0, 1]);
        let outcome = session.reload_changed(&next, &changed, &mut vec![]);
        assert_eq!(outcome, Ok(Reload::Swapped { functions }), "{text}");
        assert_eq!(main(), shown(text));
        last = next;
    }
}
