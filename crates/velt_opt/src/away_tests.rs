//! Every body of a large program is written down and read again (`crate::away`). A list that was moved has no
//! room beyond what it holds; one left where it is keeps what these tests gave it.

use velt_vir::vir::{BinOp, Linkage, Program, Ty};

use crate::testkit::builder::*;
use crate::{away, const_fields, inline, rounds, PassTimings, Served};

/// More functions than one block has, one of them only declared, with room in each list.
fn program() -> Program {
    let mut pb = ProgramBuilder::new();
    for n in 0..150 {
        let mut fb = FuncBuilder::new(&format!("f{n}"), &[Ty::I64], Ty::I64, Linkage::Export);
        let x = fb.param(0);
        let y = fb.local(Ty::I64);
        let b = fb.block();
        // Nothing here for a pass to change.
        fb.assign(b, y, bin(BinOp::Mul, copy_local(x), copy_local(x)));
        fb.ret(b, copy_local(y));
        pb.add(fb.finish());
    }
    let mut p = pb.finish();
    p.funcs[70].blocks.clear();
    for f in &mut p.funcs {
        f.blocks.reserve_exact(9);
        f.blocks.iter_mut().for_each(|b| b.stmts.reserve_exact(9));
    }
    p
}

/// Has no list of `p` room left?
fn moved(p: &Program) -> bool {
    p.funcs.iter().filter(|f| f.has_body()).all(|f| {
        let full = |b: &velt_vir::vir::BasicBlock| b.stmts.capacity() == b.stmts.len();
        f.blocks.capacity() == f.blocks.len() && f.blocks.iter().all(full)
    })
}

#[test]
fn a_program_written_down_and_read_again_is_the_same() {
    let mut p = program();
    // One that was away already.
    p.funcs[3].pack();
    let whole = {
        let mut p = p.clone();
        p.funcs[3].unpack();
        format!("{:?}", p.funcs)
    };
    away::all(&mut p);
    let away = p.funcs.iter().filter(|f| f.is_packed()).count();
    assert_eq!(away, p.funcs.len() - 1, "all but the declared one");
    away::rewrite(&mut p, &mut PassTimings::new());
    assert_eq!(format!("{:?}", p.funcs), whole);
    assert!(moved(&p) && !p.funcs.iter().any(|f| f.is_packed()));
}

#[test]
fn a_round_that_puts_functions_away_moves_those_it_does_not_change() {
    for puts_away in [true, false] {
        let mut p = program();
        let mut budget = inline::Budget::for_program(&p);
        rounds::speed_round(
            &mut p,
            (&mut budget, &mut const_fields::Specializations::default()),
            Served::default(),
            (puts_away, false),
            &mut PassTimings::new(),
        );
        assert_eq!(moved(&p), puts_away);
    }
}
