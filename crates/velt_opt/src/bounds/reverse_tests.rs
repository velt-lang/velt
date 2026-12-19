//! Unit tests for an in-place reversal (permutations' flip: `while (i < j) { t = xs[i];
//! xs[i] = xs[j]; xs[j] = t; i++; j--; }`): each access checks its own cast of a copy of `i` or
//! `j`, so a write's check is decided only when that cast is known equal to the one a read before
//! it checked.

use super::*;
use crate::interp::{Interp, RecordingHost};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BlockId, Program};

/// `main(k, len)`: the reversal's checks for `i` from 0 and `j` from `k` while `i < j`, against
/// `len`; returns 101 to 104 for the check that fails, else 7. The checks of the two writes are
/// returned (`xs[i] = ..`, `xs[j] = ..`).
fn program() -> (Program, [BlockId; 2]) {
    let mut pb = ProgramBuilder::new();
    let hdr = pb.agg(
        velt_vir::ARRAY_AGG_NAME,
        24,
        8,
        &[(Ty::Ptr, 0), (Ty::U64, 8), (Ty::U64, 16)],
    );
    let mut fb = FuncBuilder::export("main", &[Ty::I64, Ty::U64], Ty::U64);
    let (k, n) = (fb.param(0), fb.param(1));
    let [b0, head, read_i, read_j, write_i, write_j, step, done]: [BlockId; 8] =
        std::array::from_fn(|_| fb.block());
    let fails: [BlockId; 4] = std::array::from_fn(|_| fb.block());
    // An array header of length `n`, its length read once (`len`); two more reads, compared with
    // a signed index as `u64`, open the pass's gate (`has_repeated_read_check`).
    let (xs, len) = (fb.local(Ty::Agg(hdr)), fb.local(Ty::U64));
    let null = Operand::Const(Const::Int(0), Ty::Ptr);
    fb.assign(
        b0,
        xs,
        Rvalue::Aggregate(hdr, vec![null, copy_local(n), copy_local(n)]),
    );
    fb.assign(b0, len, Rvalue::Use(copy_place(field(xs, 1))));
    for _ in 0..2 {
        let (u, l, c) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::Bool));
        fb.assign(b0, u, Rvalue::Cast(copy_local(k), Ty::U64));
        fb.assign(b0, l, Rvalue::Use(copy_place(field(xs, 1))));
        fb.assign(b0, c, bin(BinOp::Lt, copy_local(u), copy_local(l)));
    }
    let (i, j) = (fb.local(Ty::I64), fb.local(Ty::I64));
    fb.assign(b0, i, Rvalue::Use(int(0, Ty::I64)));
    fb.assign(b0, j, Rvalue::Use(copy_local(k)));
    fb.goto(b0, head);
    let c = fb.local(Ty::Bool);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(j)));
    fb.branch(head, c, read_i, done);
    // `t = xs[i]`: the read's own cast of `i`.
    let (ui, ci) = (fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(read_i, ui, Rvalue::Cast(copy_local(i), Ty::U64));
    fb.assign(read_i, ci, bin(BinOp::Lt, copy_local(ui), copy_local(len)));
    fb.branch(read_i, ci, read_j, fails[0]);
    // `xs[j]` read: the write `xs[i] = ..`'s cast of `i` is made first, then a copy of `j`, its
    // cast, and a copy of that cast (the element address is computed from the copy, later).
    let (wi, jc, uj, uj_kept, cj) = (
        fb.local(Ty::U64),
        fb.local(Ty::I64),
        fb.local(Ty::U64),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
    );
    fb.assign(read_j, wi, Rvalue::Cast(copy_local(i), Ty::U64));
    fb.assign(read_j, jc, Rvalue::Use(copy_local(j)));
    fb.assign(read_j, uj, Rvalue::Cast(copy_local(jc), Ty::U64));
    fb.assign(read_j, uj_kept, Rvalue::Use(copy_local(uj)));
    fb.assign(read_j, cj, bin(BinOp::Lt, copy_local(uj), copy_local(len)));
    fb.branch(read_j, cj, write_i, fails[1]);
    // `xs[i] = xs[j]`: the write's check of its cast of `i`, after a use of the kept cast of `j`.
    let (addr, cwi) = (fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(
        write_i,
        addr,
        bin(BinOp::Mul, copy_local(uj_kept), int(8, Ty::U64)),
    );
    fb.assign(
        write_i,
        cwi,
        bin(BinOp::Lt, copy_local(wi), copy_local(len)),
    );
    fb.branch(write_i, cwi, write_j, fails[2]);
    // `xs[j] = t`: another copy of `j`, cast, checked.
    let (jc2, wj, cwj) = (fb.local(Ty::I64), fb.local(Ty::U64), fb.local(Ty::Bool));
    fb.assign(write_j, jc2, Rvalue::Use(copy_local(j)));
    fb.assign(write_j, wj, Rvalue::Cast(copy_local(jc2), Ty::U64));
    fb.assign(
        write_j,
        cwj,
        bin(BinOp::Lt, copy_local(wj), copy_local(len)),
    );
    fb.branch(write_j, cwj, step, fails[3]);
    let (i2, j2) = (fb.local(Ty::I64), fb.local(Ty::I64));
    fb.assign(step, i2, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    fb.assign(step, i, Rvalue::Use(copy_local(i2)));
    fb.assign(step, j2, bin(BinOp::Sub, copy_local(j), int(1, Ty::I64)));
    fb.assign(step, j, Rvalue::Use(copy_local(j2)));
    fb.goto(step, head);
    fb.ret(done, int(7, Ty::U64));
    for (n, f) in fails.into_iter().enumerate() {
        fb.ret(f, int(101 + n as i128, Ty::U64));
    }
    pb.add(fb.finish());
    (pb.finish(), [write_i, write_j])
}

fn run_main(p: &Program, k: i64, len: u64) -> u64 {
    let mut interp = Interp::new(p, RecordingHost::default());
    interp
        .call_symbol("main", &[k as u64, len])
        .expect("main returns")
}

#[test]
fn a_write_after_a_read_of_the_same_index_needs_no_check() {
    let (orig, writes) = program();
    let mut p = orig.clone();
    let aggs = p.aggs.clone();
    run(&aggs, &mut p.funcs[0]);
    assert_valid(&p);
    for k in [-3i64, -1, 0, 1, 2, 5, 8, 9, 12] {
        for len in [0u64, 1, 3, 9] {
            assert_eq!(
                run_main(&p, k, len),
                run_main(&orig, k, len),
                "k {k} len {len}"
            );
        }
    }
    for (w, b) in ["xs[i] =", "xs[j] ="].into_iter().zip(writes) {
        assert!(
            matches!(
                p.funcs[0].blocks[b.0 as usize].term,
                Terminator::Branch {
                    cond: Operand::Const(Const::Bool(true), _),
                    ..
                }
            ),
            "{w} keeps its check"
        );
    }
}
