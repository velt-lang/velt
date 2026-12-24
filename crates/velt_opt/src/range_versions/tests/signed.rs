//! Loops counted by an `i32` or an `i64` ([`super::signed`]): each runs in the reference interpreter before
//! and after the pass, on lengths, bases, bounds and starts up to the type's edges, where the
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
    /// The counter, the bound and the bases are `i64`.
    wide: bool,
    down: bool,
    strict: bool,
    step: i32,
    bases: usize,
    a_offsets: Vec<i32>,
    b_offsets: Vec<i32>,
    /// A constant bound instead of `d`.
    bound: Option<i32>,
    twist: Twist,
}

/// Most iterations of a loop.
const CAP: u64 = 100;

impl Signed {
    fn up() -> Signed {
        Signed {
            wide: false,
            down: false,
            strict: true,
            step: 1,
            bases: 1,
            a_offsets: vec![0, -1, 2],
            b_offsets: vec![0],
            bound: None,
            twist: Twist::None,
        }
    }

    fn down() -> Signed {
        Signed {
            down: true,
            ..Signed::up()
        }
    }

    /// The type of the counter, the bound and the bases.
    fn ty(&self) -> Ty {
        match self.wide {
            true => Ty::I64,
            false => Ty::I32,
        }
    }

    fn program(&self) -> Program {
        let t = self.ty();
        let mut pb = ProgramBuilder::new();
        let params = [Ty::U64, Ty::U64, t, t, t, t];
        let mut fb = FuncBuilder::new("f", &params, Ty::U64, Linkage::Export);
        let [la, lb, b0, b1, d, i0] = [0, 1, 2, 3, 4, 5].map(|i| fb.param(i));
        let (i, sum, count) = (fb.local(t), fb.local(Ty::U64), fb.local(Ty::U64));
        let entry = fb.block();
        fb.assign(entry, i, Rvalue::Use(copy_local(i0)));
        fb.assign(entry, sum, Rvalue::Use(int(0, Ty::U64)));
        fb.assign(entry, count, Rvalue::Use(int(0, Ty::U64)));
        let head = fb.block();
        fb.goto(entry, head);
        let bound = match self.bound {
            Some(k) => int(k.into(), t),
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
        let temp = fb.local(t);
        fb.assign(entry, temp, Rvalue::Use(int(0, t)));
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
        let next = fb.local(t);
        let step = i128::from(self.step);
        let change = match (self.down, self.twist) {
            (false, Twist::Away) => bin(BinOp::Sub, copy_local(i), int(step, t)),
            (true, Twist::Away) => bin(BinOp::Add, copy_local(i), int(step, t)),
            (false, _) => bin(BinOp::Add, copy_local(i), int(step, t)),
            (true, Twist::AddNegative) => bin(BinOp::Add, copy_local(i), int(-step, t)),
            (true, _) => bin(BinOp::Sub, copy_local(i), int(step, t)),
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
                let t = fb.local(t);
                fb.assign(b, t, bin(BinOp::Add, copy_local(s), x));
                t
            };
            let mut s = i;
            if of_a && self.twist == Twist::MinusCounter {
                // `k - i`, or `b0 - i`.
                let from = if bases.is_empty() {
                    int(k.into(), t)
                } else {
                    copy_local(b0)
                };
                s = fb.local(t);
                fb.assign(cur, s, bin(BinOp::Sub, from, copy_local(i)));
            } else {
                if of_a && self.twist == Twist::DoubleCounter {
                    s = add(&mut fb, cur, s, copy_local(i));
                }
                for b in bases {
                    s = add(&mut fb, cur, s, copy_local(b));
                }
                if of_a && self.twist == Twist::MinusBase {
                    let t = fb.local(t);
                    fb.assign(cur, t, bin(BinOp::Sub, copy_local(s), copy_local(b0)));
                    s = t;
                }
                s = add(&mut fb, cur, s, int(k.into(), t));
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

impl Signed {
    /// The bits of an argument of the counter's type.
    fn arg(&self, x: i64) -> u64 {
        match self.wide {
            true => x as u64,
            false => u64::from(x as i32 as u32),
        }
    }

    /// The smallest and the largest value of the counter's type.
    fn ends(&self) -> (i64, i64) {
        match self.wide {
            true => (i64::MIN, i64::MAX),
            false => (i32::MIN.into(), i32::MAX.into()),
        }
    }

    /// Values where sums and the counter wrap, and around 0.
    fn edges(&self) -> Vec<i64> {
        let (min, max) = self.ends();
        let mut edges = vec![min, min + 1, -7, -1, 0, 1, 3, 50, max - 2, max];
        if self.wide {
            // About where the check in front stops trusting a value.
            edges.extend([-(1 << 60) - 1, -(1 << 60), 1 << 60, (1 << 60) + 1]);
        }
        edges
    }
}

/// Lengths, bases, bounds and starts at the edges.
fn grid(shape: &Signed) -> Vec<[u64; 6]> {
    let (min, max) = shape.ends();
    let arg = |x: i64| shape.arg(x);
    let lens = [0, 1, 60, 1 << 31, u64::MAX];
    let mut grid = vec![];
    for la in lens {
        for lb in [60, 0] {
            for b0 in [-5, 0, max - 1, max, min] {
                for d in shape.edges() {
                    for i0 in shape.edges() {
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
    for args in grid(shape).iter().chain(extra) {
        let (_, before) = steps(p, args);
        assert_ne!(before, Err(Trap::OutOfFuel), "{shape:?} f{args:?}");
        assert_eq!(steps(q, args).1, before, "{shape:?} f{args:?}");
    }
}

/// A range where every check holds: the loop runs [`CAP`] / 2 iterations or more.
fn inside(shape: &Signed) -> [u64; 6] {
    let (from, to) = (10, 10 + 60 * shape.step);
    let (d, i0) = if shape.down { (from, to) } else { (to, from) };
    let arg = |x: i32| shape.arg(x.into());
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
    for wide in [false, true] {
        for shape in [Signed::up(), Signed::down()] {
            copies_and_agrees(&Signed { wide, ..shape });
        }
    }
}

#[test]
fn every_form_of_the_head_s_test_is_read() {
    for (wide, down) in [(false, false), (false, true), (true, false), (true, true)] {
        for strict in [true, false] {
            for bound in [None, Some(40), Some(-3)] {
                let shape = Signed {
                    wide,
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
    for (wide, down) in [(false, false), (false, true), (true, false), (true, true)] {
        for (step, bases, a_offsets, b_offsets) in [
            (3, 0, vec![0], vec![]),
            (3, 2, vec![-4, 0, 7], vec![1, -2]),
            (1, 3, vec![5], vec![0]),
            (2, 1, vec![0], vec![-1, 0, 1]),
        ] {
            let shape = Signed {
                wide,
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
        copies_and_agrees(&Signed {
            wide: true,
            ..shape
        });
    }
}

#[test]
fn ranges_that_just_fit_are_copied() {
    // `a[i - 1]`, `a[i]` and `a[i + 1]`: going up from 1, the last index (`d - 1 + 1`, or
    // `d + 1` with `<=`) is `a`'s last element; going down to `d`, the first (`d + 1 - 1`, or
    // `d - 1`) is element 0.
    for (wide, down) in [(false, false), (false, true), (true, false), (true, true)] {
        for strict in [true, false] {
            let shape = Signed {
                wide,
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
            let gap = i64::from(strict);
            let arg = |x: i64| shape.arg(x);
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
    for (wide, down) in [(false, false), (false, true), (true, false), (true, true)] {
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
                wide,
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

#[test]
fn the_length_the_head_tests_itself_needs_no_copy() {
    // `for (let i = 0; i < n; i++) a[i]`, `n` the length cast to `i64` in front of the loop.
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::new("f", &[Ty::U64], Ty::U64, Linkage::Export);
    let la = fb.param(0);
    let (i, n, u) = (fb.local(Ty::I64), fb.local(Ty::I64), fb.local(Ty::U64));
    let (c, ok) = (fb.local(Ty::Bool), fb.local(Ty::Bool));
    let [entry, head, body, latch, exit] = [(); 5].map(|_| fb.block());
    fb.assign(entry, n, Rvalue::Cast(copy_local(la), Ty::I64));
    fb.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    fb.assign(body, u, Rvalue::Cast(copy_local(i), Ty::U64));
    fb.assign(body, ok, bin(BinOp::Lt, copy_local(u), copy_local(la)));
    fb.branch(body, ok, latch, exit);
    fb.assign(latch, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    fb.goto(latch, head);
    fb.ret(exit, copy_local(la));
    pb.add(fb.finish());
    assert!(!versioned(&pb.finish()).1);
}
