//! Loops counted by an `i32` ([`super::signed`]): each runs in the reference interpreter before
//! and after the pass, on lengths, bases, bounds and starts up to `i32`'s edges, where the
//! counter and the indices wrap. The loop sums the indices it checks, so a copy that computes
//! one differently (its `u64` counter plus what is added) gives another result.

use super::*;

/// How the loop departs from the plain shape.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Twist {
    None,
    /// The counter is changed before the checks, which see the next value.
    IncrementFirst,
    /// The first index is summed before the increment and sign-extended after it.
    CastAfterIncrement,
    /// `b0` is assigned (to itself) in the loop.
    AssignBase,
    /// `la` is assigned (to itself) in the loop.
    AssignLimit,
    /// `a`'s indices are `i + i + ...`.
    DoubleCounter,
    /// The checks are written `la > u`.
    Swapped,
    /// Going down, the counter is `i = add i, -S`.
    AddNegative,
    /// The counter steps away from the bound: `i = sub i, S` going up, `add` going down.
    Away,
    /// `a`'s indices subtract `b0`: `i - b0 + k`.
    MinusBase,
    /// `a`'s indices subtract the counter: `k - i`, or `b0 - i` with a base.
    MinusCounter,
    /// `a`'s first index is a temporary assigned only in the first iterations (`count < 3`),
    /// on one branch, and read after the join: later iterations check its old value.
    BranchTemp,
    /// The head is written the other way round: `D > i` for `i < D`, and so on.
    HeadSwapped,
}

/// `for (i = i0; i <op> D; i += step)` (or `-= step` going down), whose body checks, in order,
/// `(i + bases + k) as u64 < la` for each `k` of `a_offsets` and `(i + k) as u64 < lb` for each
/// of `b_offsets`, all sums `i32`, and adds each checked index to a sum. The function is
/// `f(la, lb, b0, b1, d, i0)`: two lengths, two bases (an index adds `b0`, `b0 + b1` or
/// `b0 + b1 + b0`), the bound and the start. It stops after [`CAP`] iterations, and returns
/// `sum * 64 + (i as u64 << 20) + where`: 0 at the head's exit, 1 + the check's number where
/// one fails, 63 at the cap.
#[derive(Clone, Debug)]
struct Signed {
    down: bool,
    strict: bool,
    step: i32,
    bases: usize,
    a_offsets: Vec<i32>,
    b_offsets: Vec<i32>,
    /// The counter's type, and that of the bases, the bound and the start: `i32` or `i64`.
    ty: Ty,
    /// A constant bound instead of `d`.
    bound: Option<i32>,
    twist: Twist,
}

/// Most iterations of a loop.
const CAP: u64 = 100;

impl Signed {
    fn up() -> Signed {
        Signed {
            down: false,
            strict: true,
            step: 1,
            bases: 1,
            a_offsets: vec![0, -1, 2],
            b_offsets: vec![0],
            bound: None,
            ty: Ty::I32,
            twist: Twist::None,
        }
    }

    fn down() -> Signed {
        Signed {
            down: true,
            ..Signed::up()
        }
    }

    fn program(&self) -> Program {
        let ty = self.ty;
        let mut pb = ProgramBuilder::new();
        let params = [Ty::U64, Ty::U64, ty, ty, ty, ty];
        let mut fb = FuncBuilder::new("f", &params, Ty::U64, Linkage::Export);
        let [la, lb, b0, b1, d, i0] = [0, 1, 2, 3, 4, 5].map(|i| fb.param(i));
        let (i, sum, count) = (fb.local(ty), fb.local(Ty::U64), fb.local(Ty::U64));
        let entry = fb.block();
        fb.assign(entry, i, Rvalue::Use(copy_local(i0)));
        fb.assign(entry, sum, Rvalue::Use(int(0, Ty::U64)));
        fb.assign(entry, count, Rvalue::Use(int(0, Ty::U64)));
        let head = fb.block();
        fb.goto(entry, head);
        let bound = match self.bound {
            Some(k) => int(k.into(), ty),
            None => copy_local(d),
        };
        let op = match (self.down, self.strict) {
            (false, true) => BinOp::Lt,
            (false, false) => BinOp::Le,
            (true, true) => BinOp::Gt,
            (true, false) => BinOp::Ge,
        };
        let c = fb.local(Ty::Bool);
        let test = if self.twist == Twist::HeadSwapped {
            let swapped = match op {
                BinOp::Lt => BinOp::Gt,
                BinOp::Le => BinOp::Ge,
                BinOp::Gt => BinOp::Lt,
                _ => BinOp::Le,
            };
            bin(swapped, bound, copy_local(i))
        } else {
            bin(op, copy_local(i), bound)
        };
        fb.assign(head, c, test);
        // `BranchTemp`'s temporary, given a value in front of the loop.
        let temp = fb.local(ty);
        fb.assign(entry, temp, Rvalue::Use(int(0, ty)));
        let (body, exit) = (fb.block(), fb.block());
        fb.branch(head, c, body, exit);
        let finish = |fb: &mut FuncBuilder, b: BlockId, extra: u64| {
            let (r, w) = (fb.local(Ty::U64), fb.local(Ty::U64));
            fb.assign(b, r, bin(BinOp::Mul, copy_local(sum), int(64, Ty::U64)));
            fb.assign(b, w, Rvalue::Cast(copy_local(i), Ty::U64));
            fb.assign(b, w, bin(BinOp::Mul, copy_local(w), int(1 << 20, Ty::U64)));
            fb.assign(b, r, bin(BinOp::Add, copy_local(r), copy_local(w)));
            fb.assign(
                b,
                r,
                bin(BinOp::Add, copy_local(r), int(extra.into(), Ty::U64)),
            );
            fb.ret(b, copy_local(r));
        };
        finish(&mut fb, exit, 0);
        let mut cur = body;
        match self.twist {
            Twist::AssignBase => fb.assign(cur, b0, Rvalue::Use(copy_local(b0))),
            Twist::AssignLimit => fb.assign(cur, la, Rvalue::Use(copy_local(la))),
            _ => {}
        }
        let next = fb.local(ty);
        let step = i128::from(self.step);
        let change = match (self.down, self.twist) {
            (false, Twist::Away) => bin(BinOp::Sub, copy_local(i), int(step, ty)),
            (true, Twist::Away) => bin(BinOp::Add, copy_local(i), int(step, ty)),
            (false, _) => bin(BinOp::Add, copy_local(i), int(step, ty)),
            (true, Twist::AddNegative) => bin(BinOp::Add, copy_local(i), int(-step, ty)),
            (true, _) => bin(BinOp::Sub, copy_local(i), int(step, ty)),
        };
        let increment = |fb: &mut FuncBuilder, b: BlockId| {
            fb.assign(b, next, change.clone());
            fb.assign(b, i, Rvalue::Use(copy_local(next)));
        };
        let mut incremented = false;
        if self.twist == Twist::IncrementFirst {
            increment(&mut fb, cur);
            incremented = true;
        }
        let a_bases: Vec<Local> = [b0, b1, b0].into_iter().take(self.bases).collect();
        let checks = (self.a_offsets.iter()).map(|&k| (la, a_bases.clone(), k, true));
        let checks = checks.chain(self.b_offsets.iter().map(|&k| (lb, vec![], k, false)));
        for (number, (limit, bases, k, of_a)) in (1..).zip(checks.collect::<Vec<_>>()) {
            let add = |fb: &mut FuncBuilder, b: BlockId, s: Local, x: Operand| {
                let t = fb.local(ty);
                fb.assign(b, t, bin(BinOp::Add, copy_local(s), x));
                t
            };
            let mut s = i;
            if of_a && self.twist == Twist::MinusCounter {
                // `k - i`, or `b0 - i`.
                let from = if bases.is_empty() {
                    int(k.into(), ty)
                } else {
                    copy_local(b0)
                };
                s = fb.local(ty);
                fb.assign(cur, s, bin(BinOp::Sub, from, copy_local(i)));
            } else {
                if of_a && self.twist == Twist::DoubleCounter {
                    s = add(&mut fb, cur, s, copy_local(i));
                }
                for b in bases {
                    s = add(&mut fb, cur, s, copy_local(b));
                }
                if of_a && self.twist == Twist::MinusBase {
                    let t = fb.local(ty);
                    fb.assign(cur, t, bin(BinOp::Sub, copy_local(s), copy_local(b0)));
                    s = t;
                }
                s = add(&mut fb, cur, s, int(k.into(), ty));
            }
            if of_a && number == 1 && self.twist == Twist::BranchTemp {
                // `if (count < 3) temp = s;` then the check of `temp`.
                let (early, set, join) = (fb.local(Ty::Bool), fb.block(), fb.block());
                fb.assign(
                    cur,
                    early,
                    bin(BinOp::Lt, copy_local(count), int(3, Ty::U64)),
                );
                fb.branch(cur, early, set, join);
                fb.assign(set, temp, Rvalue::Use(copy_local(s)));
                fb.goto(set, join);
                cur = join;
                s = temp;
            }
            if self.twist == Twist::CastAfterIncrement && !incremented {
                increment(&mut fb, cur);
                incremented = true;
            }
            let (u, ok) = (fb.local(Ty::U64), fb.local(Ty::Bool));
            fb.assign(cur, u, Rvalue::Cast(copy_local(s), Ty::U64));
            let test = if self.twist == Twist::Swapped {
                bin(BinOp::Gt, copy_local(limit), copy_local(u))
            } else {
                bin(BinOp::Lt, copy_local(u), copy_local(limit))
            };
            fb.assign(cur, ok, test);
            let (yes, no) = (fb.block(), fb.block());
            fb.branch(cur, ok, yes, no);
            finish(&mut fb, no, number);
            cur = yes;
            fb.assign(cur, sum, bin(BinOp::Add, copy_local(sum), copy_local(u)));
        }
        fb.assign(cur, sum, bin(BinOp::Add, copy_local(sum), int(1, Ty::U64)));
        fb.assign(
            cur,
            count,
            bin(BinOp::Add, copy_local(count), int(1, Ty::U64)),
        );
        if !incremented {
            increment(&mut fb, cur);
        }
        let (more, capped) = (fb.local(Ty::Bool), fb.block());
        fb.assign(
            cur,
            more,
            bin(BinOp::Lt, copy_local(count), int(CAP.into(), Ty::U64)),
        );
        fb.branch(cur, more, head, capped);
        finish(&mut fb, capped, 63);
        pb.add(fb.finish());
        pb.finish()
    }
}

/// An `i32` argument's bits.
fn arg(x: i32) -> u64 {
    u64::from(x as u32)
}

/// The values of `i32` where sums and the counter wrap, and around 0.
const EDGES: [i32; 10] = [
    i32::MIN,
    i32::MIN + 1,
    -7,
    -1,
    0,
    1,
    3,
    50,
    i32::MAX - 2,
    i32::MAX,
];

/// `i64` values where sums and the counter wrap, around 0 and around the check's term limit.
const EDGES_64: [i64; 13] = [
    i64::MIN,
    -(1 << 60) - 1,
    -(1 << 60),
    -7,
    -1,
    0,
    1,
    3,
    50,
    1 << 60,
    (1 << 60) + 1,
    i64::MAX - 2,
    i64::MAX,
];

/// Lengths, bases, bounds and starts at the edges, for a loop counted by `ty`.
fn grid(ty: Ty) -> Vec<[u64; 6]> {
    if ty == Ty::I32 {
        return grid_32();
    }
    let mut grid = vec![];
    for la in [0, 1, 60, 1 << 61, u64::MAX] {
        for lb in [60, 0] {
            for b0 in [-5, 0, 1 << 60, (1 << 60) + 1, i64::MAX, i64::MIN] {
                for d in EDGES_64 {
                    for i0 in EDGES_64 {
                        grid.push([la, lb, b0 as u64, 2, d as u64, i0 as u64]);
                    }
                }
            }
        }
    }
    grid
}

/// Lengths, bases, bounds and starts at the edges.
fn grid_32() -> Vec<[u64; 6]> {
    let lens = [0, 1, 60, 1 << 31, u64::MAX];
    let mut grid = vec![];
    for la in lens {
        for lb in [60, 0] {
            for b0 in [-5, 0, i32::MAX - 1, i32::MAX, i32::MIN] {
                for d in EDGES {
                    for i0 in EDGES {
                        grid.push([la, lb, arg(b0), arg(2), arg(d), arg(i0)]);
                    }
                }
            }
        }
    }
    grid
}

/// The steps `f(args)` takes and its result.
fn steps(p: &Program, args: &[u64; 6]) -> (u64, Result<u64, Trap>) {
    let mut a = Interp::new(p, Headers::default());
    a.set_fuel(1_000_000);
    let r = a.call_symbol("f", args);
    (1_000_000 - a.fuel(), r)
}

/// `p` and `q` agree on every point of the grid and on `extra`.
fn agree_everywhere(shape: &Signed, p: &Program, q: &Program, extra: &[[u64; 6]]) {
    for args in grid(shape.ty).iter().chain(extra) {
        let (_, before) = steps(p, args);
        assert_ne!(before, Err(Trap::OutOfFuel), "{shape:?} f{args:?}");
        assert_eq!(steps(q, args).1, before, "{shape:?} f{args:?}");
    }
}

/// A range where every check holds: the loop runs [`CAP`] / 2 iterations or more.
fn inside(shape: &Signed) -> [u64; 6] {
    let (from, to) = (10, 10 + 60 * shape.step);
    let (d, i0) = if shape.down { (from, to) } else { (to, from) };
    [4000, 4000, arg(5), arg(2), arg(d), arg(i0)]
}

/// The shape is copied, agrees with the original everywhere, and the copy runs its checks
/// nowhere it holds.
fn copies_and_agrees(shape: &Signed) {
    let p = shape.program();
    let (q, changed) = versioned(&p);
    assert!(changed, "{shape:?}");
    let point = inside(shape);
    agree_everywhere(shape, &p, &q, &[point]);
    let ((before, r), (after, s)) = (steps(&p, &point), steps(&q, &point));
    assert_eq!(r, s);
    let checks = (shape.a_offsets.len() + shape.b_offsets.len()) as u64;
    // Each check is a compare and a branch the copy no longer runs, per iteration.
    assert!(
        after + 30 * checks <= before,
        "{shape:?}: {before} steps before, {after} after"
    );
}

/// The shape is left alone, or, where the pass copies it, agrees with the original.
fn not_copied(shape: &Signed) {
    let p = shape.program();
    let (q, changed) = versioned(&p);
    agree_everywhere(shape, &p, &q, &[inside(shape)]);
    assert!(!changed, "{shape:?}");
}

#[test]
fn a_loop_up_and_a_loop_down_run_without_their_checks_and_agree_at_every_edge() {
    for shape in [Signed::up(), Signed::down()] {
        copies_and_agrees(&shape);
    }
}

#[test]
fn every_form_of_the_head_s_test_is_read() {
    for down in [false, true] {
        for strict in [true, false] {
            for bound in [None, Some(40), Some(-3)] {
                let shape = Signed {
                    down,
                    strict,
                    bound,
                    ..Signed::up()
                };
                if bound.is_some() {
                    // The start and the bases still vary; the bound is the constant.
                    let p = shape.program();
                    let (q, changed) = versioned(&p);
                    assert!(changed, "{shape:?}");
                    agree_everywhere(&shape, &p, &q, &[]);
                } else {
                    copies_and_agrees(&shape);
                }
            }
        }
    }
}

#[test]
fn steps_offsets_and_bases_other_than_one_agree() {
    for down in [false, true] {
        for (step, bases, a_offsets, b_offsets) in [
            (3, 0, vec![0], vec![]),
            (3, 2, vec![-4, 0, 7], vec![1, -2]),
            (1, 3, vec![5], vec![0]),
            (2, 1, vec![0], vec![-1, 0, 1]),
        ] {
            let shape = Signed {
                down,
                step,
                bases,
                a_offsets,
                b_offsets,
                ..Signed::up()
            };
            copies_and_agrees(&shape);
        }
    }
}

#[test]
fn the_other_forms_of_the_check_and_of_the_step_are_read() {
    for shape in [
        Signed {
            twist: Twist::Swapped,
            ..Signed::up()
        },
        Signed {
            twist: Twist::AddNegative,
            ..Signed::down()
        },
        Signed {
            twist: Twist::HeadSwapped,
            ..Signed::up()
        },
        Signed {
            twist: Twist::HeadSwapped,
            ..Signed::down()
        },
        // Down to `MIN + 1` and below by 2: one step past the last value wraps to `MAX`.
        Signed {
            strict: false,
            step: 2,
            a_offsets: vec![0],
            b_offsets: vec![],
            ..Signed::down()
        },
    ] {
        copies_and_agrees(&shape);
    }
}

#[test]
fn ranges_that_just_fit_are_copied() {
    // `a[i - 1]`, `a[i]` and `a[i + 1]`: going up from 1, the last index (`d - 1 + 1`, or
    // `d + 1` with `<=`) is `a`'s last element; going down to `d`, the first (`d + 1 - 1`, or
    // `d - 1`) is element 0.
    for down in [false, true] {
        for strict in [true, false] {
            let shape = Signed {
                down,
                strict,
                bases: 0,
                a_offsets: vec![-1, 0, 1],
                b_offsets: vec![],
                ..Signed::up()
            };
            let p = shape.program();
            let (q, changed) = versioned(&p);
            assert!(changed, "{shape:?}");
            let gap = i32::from(strict);
            let point = if down {
                [4000, 4000, 0, 0, arg(1 - gap), arg(70)]
            } else {
                [(70 - gap + 2) as u64, 4000, 0, 0, arg(70), arg(1)]
            };
            let ((before, r), (after, s)) = (steps(&p, &point), steps(&q, &point));
            assert_eq!(r, s, "{shape:?}");
            assert!(r.is_ok_and(|r| r % 64 == 0), "{shape:?}: every check holds");
            assert!(
                after + 90 <= before,
                "{shape:?}: {before} steps before, {after} after"
            );
        }
    }
}

#[test]
fn checks_the_counter_does_not_bound_are_not_decided() {
    for down in [false, true] {
        for twist in [
            Twist::IncrementFirst,
            Twist::CastAfterIncrement,
            Twist::AssignBase,
            Twist::AssignLimit,
            Twist::DoubleCounter,
            Twist::Away,
            Twist::MinusBase,
            Twist::MinusCounter,
            Twist::BranchTemp,
        ] {
            let shape = Signed {
                down,
                twist,
                a_offsets: vec![1],
                b_offsets: vec![],
                ..Signed::up()
            };
            not_copied(&shape);
        }
    }
}

/// The same loops counted by an `i64` (fannkuch-redux's `for (let i = 0; i < n; i++)` with
/// `n: i64`): copied, and agreeing with the original at `i64`'s edges and on both sides of the
/// check's limit on each term (±2^60); the checks the counter does not bound are left alone.
#[test]
fn loops_counted_by_an_i64_run_without_their_checks_and_agree_at_every_edge() {
    let wide = |s: Signed| Signed { ty: Ty::I64, ..s };
    for down in [false, true] {
        let plain = wide(if down { Signed::down() } else { Signed::up() });
        copies_and_agrees(&plain);
        for strict in [true, false] {
            for bound in [None, Some(40), Some(-3)] {
                let shape = Signed {
                    strict,
                    bound,
                    ..plain.clone()
                };
                let p = shape.program();
                let (q, changed) = versioned(&p);
                assert!(changed, "{shape:?}");
                agree_everywhere(&shape, &p, &q, &[inside(&shape)]);
            }
        }
        for (step, bases, a_offsets, b_offsets) in [
            (3, 2, vec![-4, 0, 7], vec![1, -2]),
            (1, 3, vec![5], vec![0]),
            (2, 1, vec![0], vec![-1, 0, 1]),
        ] {
            copies_and_agrees(&Signed {
                step,
                bases,
                a_offsets,
                b_offsets,
                ..plain.clone()
            });
        }
        for twist in [Twist::Swapped, Twist::HeadSwapped] {
            copies_and_agrees(&Signed {
                twist,
                ..plain.clone()
            });
        }
        for twist in [
            Twist::IncrementFirst,
            Twist::AssignBase,
            Twist::AssignLimit,
            Twist::DoubleCounter,
            Twist::Away,
            Twist::MinusCounter,
        ] {
            not_copied(&Signed {
                twist,
                a_offsets: vec![1],
                b_offsets: vec![],
                ..plain.clone()
            });
        }
    }
}
