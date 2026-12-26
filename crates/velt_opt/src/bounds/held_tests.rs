//! Unit tests for the header of an array an object holds, read through a pointer to the object
//! (`(*t as Tree).1.1`): a check the program made itself decides the read's own.

use super::*;
use crate::testkit::builder::*;
use velt_vir::vir::{BlockId, Callee, Local};

/// What stands between the two checks of `i` against the length of `t.items`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Between {
    Nothing,
    /// `&(*t).items` taken, for an append's argument: a pointer into the object, not to `t`.
    Address,
    /// Another field of the object written.
    Write,
    /// A call, which may write anything.
    Call,
}

/// `f(t, i)`: `0 <= i && i < t.items.length` as the program asks it, then the check of the read.
/// Whether the read's check was decided.
fn decided(between: Between, lower: bool) -> bool {
    let mut pb = ProgramBuilder::new();
    let words = [(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)];
    let hdr = pb.agg(velt_vir::ARRAY_AGG_NAME, 24, 8, &words);
    let tree = pb.agg("Tree", 32, 8, &[(Ty::U64, 0), (Ty::Agg(hdr), 8)]);
    let other = {
        let mut fb = FuncBuilder::internal("other", &[], Ty::Unit);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
        pb.add(fb.finish())
    };
    let mut fb = FuncBuilder::export("f", &[Ty::Ptr, Ty::I32], Ty::U64);
    let (t, i) = (fb.param(0), fb.param(1));
    let at = |fields: &[u32]| Place {
        local: t,
        proj: std::iter::once(Proj::Deref(Ty::Agg(tree)))
            .chain(fields.iter().map(|f| Proj::Field(*f)))
            .collect(),
    };
    let [first, second, third, read, inside, outside]: [BlockId; 6] =
        std::array::from_fn(|_| fb.block());
    let below = |fb: &mut FuncBuilder, b: BlockId| -> Local {
        let (u, l, c) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(b, u, Rvalue::Cast(copy_local(i), Ty::U64));
        fb.assign(b, l, Rvalue::Use(copy_place(at(&[1, 1]))));
        fb.assign(b, c, bin(BinOp::Lt, copy_local(u), copy_local(l)));
        c
    };
    let c = fb.local(Ty::Bool);
    fb.assign(first, c, bin(BinOp::Ge, copy_local(i), int(0, Ty::I32)));
    match lower {
        true => fb.branch(first, c, second, outside),
        false => fb.goto(first, second),
    }
    let c = below(&mut fb, second);
    fb.branch(second, c, third, outside);
    match between {
        Between::Nothing => fb.goto(third, read),
        Between::Address => {
            let p = fb.local(Ty::Ptr);
            fb.assign(third, p, Rvalue::AddrOf(at(&[1])));
            fb.goto(third, read);
        }
        Between::Write => {
            fb.push(third, Stmt::Assign(at(&[0]), Rvalue::Use(int(1, Ty::U64))));
            fb.goto(third, read);
        }
        Between::Call => {
            let next = fb.call(third, Callee::Func(other), vec![], None);
            fb.goto(next, read);
        }
    }
    let c = below(&mut fb, read);
    fb.branch(read, c, inside, outside);
    fb.ret(inside, int(1, Ty::U64));
    fb.ret(outside, int(0, Ty::U64));
    pb.add(fb.finish());
    let mut p = pb.finish();
    let f = p.funcs.len() - 1;
    let aggs = p.aggs.clone();
    run(&aggs, &mut p.funcs[f]);
    matches!(
        &p.funcs[f].blocks[read.0 as usize].term,
        Terminator::Branch {
            cond: Operand::Const(Const::Bool(true), _),
            ..
        }
    )
}

#[test]
fn a_check_the_program_made_decides_the_reads_own() {
    for lower in [true, false] {
        assert!(decided(Between::Nothing, lower), "{lower}");
        assert!(decided(Between::Address, lower), "{lower}");
    }
}

#[test]
fn a_write_or_a_call_in_between_keeps_the_check() {
    assert!(!decided(Between::Write, true));
    assert!(!decided(Between::Call, true));
}
