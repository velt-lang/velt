//! Loops whose element checks test an index its type bounds (`narrow`): `table[b as usize]` with
//! `b: u8` runs in a copy without the check where the length is above 255, and both copies agree
//! at lengths around the bound, with the check failing where it did.

use super::*;

/// How the loop's index is made from `t = i + seed`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Index {
    /// `cast (cast t as u8) as u64`: at most 255.
    U8,
    /// `cast (cast t as u16) as u64`: at most 65535.
    U16,
    /// `t & 15`.
    Mask,
    /// `t % 10`.
    Rem,
    /// `cast (*p as u8) as u64`, `p` pointing at a `u8` slot holding `cast t as u8`.
    Loaded,
    /// `cast (cast t as i8) as u64`: a sign extension, unbounded.
    I8,
    /// The parameter `seed` itself, assigned `cast (cast t as u8) as u64` after the check: its
    /// first value is the argument.
    Param,
    /// `cast (cast seed as u8) as u64` in front of the loop: one value throughout.
    Outside,
    /// `U8`, and in another block of the function the index is `t` itself.
    AlsoWide,
}

/// What else the loop does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Twist {
    None,
    /// The check is `len > x` instead of `x < len`.
    Swapped,
    /// The loop assigns the length (to itself).
    AssignLength,
    /// The length's address is taken in front of the loop.
    AddressedLength,
    /// Where the comparison fails the function returns, as a loop exit does (`digit < radix` in
    /// `parseInt`), rather than panic: no element's check.
    Returns,
}

/// `f(len, n, seed, _, _, _)`: `for (i = 0; i < n; i++) { x = index(i + seed); if (!(x < len))
/// panic; count++ }`; returns `count * 64` (with [`Twist::Returns`], `count * 64 + 1 + x` where
/// the check fails).
fn lookup_loop(index: Index, twist: Twist) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::new("f", &[Ty::U64; 6], Ty::U64, Linkage::Export);
    let [len_p, n, seed] = [0, 1, 2].map(|i| fb.param(i));
    let (len, i, count) = (fb.local(Ty::U64), fb.local(Ty::U64), fb.local(Ty::U64));
    let entry = fb.block();
    fb.assign(entry, len, Rvalue::Use(copy_local(len_p)));
    fb.assign(entry, i, Rvalue::Use(int(0, Ty::U64)));
    fb.assign(entry, count, Rvalue::Use(int(0, Ty::U64)));
    if twist == Twist::AddressedLength {
        let p = fb.local(Ty::Ptr);
        fb.assign(entry, p, Rvalue::AddrOf(Place::local(len)));
    }
    let x = match index {
        Index::Param => seed,
        _ => fb.local(Ty::U64),
    };
    let head = fb.block();
    if index == Index::Outside {
        let b = fb.local(Ty::U8);
        fb.assign(entry, b, Rvalue::Cast(copy_local(seed), Ty::U8));
        fb.assign(entry, x, Rvalue::Cast(copy_local(b), Ty::U64));
    }
    if index == Index::AlsoWide {
        // Unreachable at run time, but an assignment of `x` the analysis must count.
        let (wide, go) = (fb.block(), fb.local(Ty::Bool));
        fb.assign(entry, go, bin(BinOp::Gt, copy_local(n), copy_local(n)));
        fb.branch(entry, go, wide, head);
        fb.assign(wide, x, Rvalue::Use(copy_local(seed)));
        fb.goto(wide, head);
    } else {
        fb.goto(entry, head);
    }
    let c = fb.local(Ty::Bool);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    let (body, exit, fail, next) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.branch(head, c, body, exit);
    let t = fb.local(Ty::U64);
    fb.assign(body, t, bin(BinOp::Add, copy_local(i), copy_local(seed)));
    let narrow_to = |fb: &mut FuncBuilder, ty: Ty| {
        let b = fb.local(ty);
        fb.assign(body, b, Rvalue::Cast(copy_local(t), ty));
        fb.assign(body, x, Rvalue::Cast(copy_local(b), Ty::U64));
    };
    match index {
        Index::U8 | Index::AlsoWide => narrow_to(&mut fb, Ty::U8),
        Index::U16 => narrow_to(&mut fb, Ty::U16),
        Index::I8 => narrow_to(&mut fb, Ty::I8),
        Index::Mask => fb.assign(body, x, bin(BinOp::BitAnd, copy_local(t), int(15, Ty::U64))),
        Index::Rem => fb.assign(body, x, bin(BinOp::Rem, copy_local(t), int(10, Ty::U64))),
        Index::Param | Index::Outside => {}
        Index::Loaded => {
            let (slot, p) = (fb.local(Ty::U8), fb.local(Ty::Ptr));
            fb.assign(body, slot, Rvalue::Cast(copy_local(t), Ty::U8));
            fb.assign(body, p, Rvalue::AddrOf(Place::local(slot)));
            let read = Place {
                local: p,
                proj: [Proj::Deref(Ty::U8)].into(),
            };
            fb.assign(body, x, Rvalue::Cast(Operand::Copy(read), Ty::U64));
        }
    }
    if twist == Twist::AssignLength {
        fb.assign(body, len, Rvalue::Use(copy_local(len)));
    }
    let ok = fb.local(Ty::Bool);
    let test = match twist {
        Twist::Swapped => bin(BinOp::Gt, copy_local(len), copy_local(x)),
        _ => bin(BinOp::Lt, copy_local(x), copy_local(len)),
    };
    fb.assign(body, ok, test);
    fb.branch(body, ok, next, fail);
    let i2 = fb.local(Ty::U64);
    fb.assign(
        next,
        count,
        bin(BinOp::Add, copy_local(count), int(1, Ty::U64)),
    );
    fb.assign(next, i2, bin(BinOp::Add, copy_local(i), int(1, Ty::U64)));
    fb.assign(next, i, Rvalue::Use(copy_local(i2)));
    if index == Index::Param {
        let b = fb.local(Ty::U8);
        fb.assign(next, b, Rvalue::Cast(copy_local(t), Ty::U8));
        fb.assign(next, seed, Rvalue::Cast(copy_local(b), Ty::U64));
    }
    fb.goto(next, head);
    let r = fb.local(Ty::U64);
    fb.assign(
        exit,
        r,
        bin(BinOp::Mul, copy_local(count), int(64, Ty::U64)),
    );
    fb.ret(exit, copy_local(r));
    let r = fb.local(Ty::U64);
    fb.assign(
        fail,
        r,
        bin(BinOp::Mul, copy_local(count), int(64, Ty::U64)),
    );
    fb.assign(fail, r, bin(BinOp::Add, copy_local(r), copy_local(x)));
    fb.assign(fail, r, bin(BinOp::Add, copy_local(r), int(1, Ty::U64)));
    if twist == Twist::Returns {
        fb.ret(fail, copy_local(r));
    } else {
        // A panic, as lowering ends an out-of-bounds path.
        let dead = fb.block();
        fb.goto(fail, dead);
        fb.term(dead, Terminator::Unreachable);
    }
    pb.add(fb.finish());
    pb.finish()
}

/// The program before and after at lengths around each index bound, counts across 255 and
/// seeds that start the index anywhere; whether the pass copied the loop.
fn decides(p: &Program) -> bool {
    let (q, changed) = versioned(p);
    let mut grid = vec![];
    for len in [0, 1, 9, 10, 15, 16, 255, 256, 257, 65535, 65536, u64::MAX] {
        for n in [0, 1, 17, 300] {
            for seed in [0, 5, 250, 65530, u64::MAX - 3] {
                grid.push([len, n, seed, 0, 0, 0]);
            }
        }
    }
    agree(p, &q, &grid);
    changed
}

/// The comparisons `q` keeps against its first parameter's copy (the length).
fn checks_left(q: &Program) -> usize {
    let f = &q.funcs[0];
    let is_check = |s: &Stmt| {
        matches!(s, Stmt::Assign(_, Rvalue::Binary(BinOp::Lt | BinOp::Gt, a, b))
            if [a, b].iter().any(|o| matches!(o, Operand::Copy(p) if p.local == Local(6))))
    };
    f.blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter(|s| is_check(s))
        .count()
}

#[test]
fn a_u8_index_runs_without_its_check_where_the_length_is_above_255() {
    for index in [
        Index::U8,
        Index::U16,
        Index::Mask,
        Index::Rem,
        Index::Loaded,
    ] {
        for twist in [Twist::None, Twist::Swapped] {
            let p = lookup_loop(index, twist);
            assert!(decides(&p), "{index:?} {twist:?}");
            let (q, _) = versioned(&p);
            // The original loop keeps its check, the copy has none, and one test is in front.
            assert_eq!(checks_left(&p), 1, "{index:?} {twist:?}");
            assert_eq!(checks_left(&q), 2, "{index:?} {twist:?}");
        }
    }
}

#[test]
fn a_check_whose_index_or_length_may_change_is_kept() {
    // A sign extension is not bounded; nor is an index also assigned a wide value elsewhere, or
    // a parameter, which holds its argument until assigned; and an index the loop does not
    // assign is one comparison throughout, which the backend takes out itself.
    for index in [Index::I8, Index::AlsoWide, Index::Param, Index::Outside] {
        assert!(!decides(&lookup_loop(index, Twist::None)), "{index:?}");
    }
    // A length the loop assigns, or one whose address is taken, is not known to stay; and a
    // comparison whose failure returns is no element's check.
    for twist in [Twist::AssignLength, Twist::AddressedLength, Twist::Returns] {
        assert!(!decides(&lookup_loop(Index::U8, twist)), "{twist:?}");
    }
}
