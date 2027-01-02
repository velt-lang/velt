//! Frame sizes (#2048): memory locals whose live ranges are disjoint share a stack slot, so a
//! long function of temporaries keeps a small frame.

use object::{Object, ObjectSection, ObjectSymbol};

use super::*;
use crate::{emit_object, CodegenOptions};

/// The stack adjustment in the prologue of `symbol` in an x86-64 ELF object: the immediate of
/// its first `sub rsp, imm` (`48 83 ec ib` or `48 81 ec id`), 0 without one.
pub(super) fn frame_size(bytes: &[u8], symbol: &str) -> u32 {
    let file = object::File::parse(bytes).unwrap();
    let sym = file
        .symbols()
        .find(|s| s.name() == Ok(symbol))
        .unwrap_or_else(|| panic!("{symbol} missing"));
    let section = file.section_by_index(sym.section_index().unwrap()).unwrap();
    let data = section.data().unwrap();
    let start = (sym.address() - section.address()) as usize;
    let code = &data[start..start + sym.size() as usize];
    let prologue = &code[..code.len().min(32)];
    for i in 0..prologue.len().saturating_sub(3) {
        match prologue[i..] {
            [0x48, 0x83, 0xec, b, ..] => return u32::from(b),
            [0x48, 0x81, 0xec, a, b, c, d, ..] => return u32::from_le_bytes([a, b, c, d]),
            _ => {}
        }
    }
    0
}

/// `fn f() -> u64`: `n` string temporaries, each built, read and dead before the next.
fn temporaries(n: usize) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let mut fb = FuncBuilder::new("many_temporaries", &[], Ty::U64, Linkage::Export);
    let sum = fb.local(Ty::U64);
    let b = fb.block();
    fb.assign(b, sum, Rvalue::Use(int(0, Ty::U64)));
    for i in 0..n {
        let t = fb.local(Ty::Agg(STR_AGG));
        fb.assign(
            b,
            t,
            Rvalue::Aggregate(
                STR_AGG,
                vec![int(i as i128, Ty::U64), int(1, Ty::U64), int(2, Ty::U64)],
            ),
        );
        let field = Operand::Copy(place(t, vec![Proj::Field(0)]));
        fb.assign(b, sum, Rvalue::Binary(BinOp::Add, copy_local(sum), field));
    }
    fb.term(b, Terminator::Return(copy_local(sum)));
    pb.add(fb.finish());
    let (main, b) = main_fb();
    pb.add(finish_main(main, b, 0));
    pb.p
}

#[test]
fn disjoint_temporaries_share_their_slot() {
    // Debug builds (no Cranelift optimization). One slot of its own per temporary made this
    // frame 24 KB.
    let program = temporaries(1000);
    let opts = CodegenOptions {
        target: "x86_64-unknown-linux-gnu".into(),
        optimize: false,
        cpu: None,
        library: false,
    };
    let bytes = emit_object(&program, &opts).unwrap();
    let size = frame_size(&bytes, "many_temporaries");
    assert!(
        size <= 64,
        "frame of 1000 disjoint temporaries is {size} bytes"
    );
}

/// `fn f(out: ptr)`: `n` calls of `step(&r)`, each with a result `r` of its own, whose error goes
/// to `out` and ends the function: what follows a call that may throw.
fn throwing_calls(n: usize) -> Program {
    let (mut pb, _) = ProgramBuilder::new();
    let result = pb.agg(AggLayout {
        name: "Result<(), Error>".into(),
        size: 16,
        align: 8,
        fields: vec![(Ty::U8, 0), (Ty::U64, 8)],
    });
    let step = pb.ext("velt_test_step", &[Ty::Ptr], Ty::Unit, false);
    let mut fb = FuncBuilder::new("throwing_calls", &[Ty::Ptr], Ty::Unit, Linkage::Export);
    let out = fb.param(0);
    let mut b = fb.block();
    let unit = || Terminator::Return(Operand::Const(Const::Unit, Ty::Unit));
    for _ in 0..n {
        let (r, at) = (fb.local(Ty::Agg(result)), fb.local(Ty::Ptr));
        let failed = fb.local(Ty::Bool);
        fb.assign(b, at, Rvalue::AddrOf(place(r, vec![])));
        let (after, bad, good) = (fb.block(), fb.block(), fb.block());
        fb.term(
            b,
            Terminator::Call {
                callee: Callee::Extern(step),
                args: vec![copy_local(at)],
                dest: None,
                next: after,
                unwind: None,
            },
        );
        let tag = Operand::Copy(place(r, vec![Proj::Field(0)]));
        fb.assign(
            after,
            failed,
            Rvalue::Binary(BinOp::Ne, tag, int(0, Ty::U8)),
        );
        fb.term(
            after,
            Terminator::Branch {
                cond: copy_local(failed),
                then: bad,
                els: good,
            },
        );
        let err = Operand::Copy(place(r, vec![Proj::Field(1)]));
        let to = place(out, vec![Proj::Deref(Ty::U64)]);
        fb.push(bad, Stmt::Assign(to, Rvalue::Use(err)));
        fb.term(bad, unit());
        b = good;
    }
    fb.term(b, unit());
    pb.add(fb.finish());
    let (main, b) = main_fb();
    pb.add(finish_main(main, b, 0));
    pb.p
}

/// Each result is dead once its error is handed on or it has none. With the ways out after all the
/// rest of the function in the planner's order, every result was live to the end: 3 KB here.
#[test]
fn results_of_calls_that_may_throw_share_their_slot() {
    let opts = CodegenOptions {
        target: "x86_64-unknown-linux-gnu".into(),
        optimize: false,
        cpu: None,
        library: false,
    };
    let bytes = emit_object(&throwing_calls(200), &opts).unwrap();
    let size = frame_size(&bytes, "throwing_calls");
    assert!(size <= 64, "frame of 200 calls' results is {size} bytes");
}
