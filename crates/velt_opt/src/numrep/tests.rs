//! Tests for `numrep`'s analysis and narrowing: hand-built functions whose shape is checked,
//! and a property test that runs random `f64` programs in the reference interpreter before and
//! after the pass (`random.rs`).

mod context;
mod int_compare;
mod int_compare_read_back;
mod intrinsics;
mod random;
mod self_compare;

use super::*;
use crate::interp::{Host, Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{BinOp, BlockId, Intrinsic, LocalDecl, Place, Program, UnOp};

/// The runtime's ToInt32, which the tests' programs call (`as_intrinsics` makes it a statement).
pub(in crate::numrep) const TO_INT32: &str = velt_vir::math::MathOp::ToInt32.symbol();

/// Runs the math externs like the runtime.
pub(super) struct MathHost;

impl Host for MathHost {
    fn call(&mut self, ext: &ExternFn, args: &[u64], _mem: &mut Memory) -> Result<u64, Trap> {
        let x = f64::from_bits(args[0]);
        Ok(match ext.symbol.as_str() {
            TO_INT32 => {
                let v = if x.is_finite() {
                    (x % 4294967296.0) as i64 as i32
                } else {
                    0
                };
                v as u32 as u64
            }
            "velt_math_trunc" => x.trunc().to_bits(),
            "velt_math_floor" => x.floor().to_bits(),
            "velt_math_fabs" => x.abs().to_bits(),
            s => return Err(Trap::Invalid(format!("unexpected call to {s}"))),
        })
    }
}

/// `p` with every call of a math operation's runtime function as the `Rvalue::Intrinsic`
/// statement that stands for it, followed by a jump to the call's successor: the tests build
/// programs with calls, and lowering emits statements (vir.rs invariant 12).
pub(in crate::numrep) fn as_intrinsics(p: Program) -> Program {
    let mut q = p;
    let ops: Vec<_> = q
        .externs
        .iter()
        .map(velt_vir::math::MathOp::of_extern)
        .collect();
    for f in &mut q.funcs {
        for bi in 0..f.blocks.len() {
            let Terminator::Call {
                callee: Callee::Extern(id),
                args,
                dest: Some(d),
                next,
                ..
            } = f.blocks[bi].term.clone()
            else {
                continue;
            };
            let Some(op) = ops[id.0 as usize] else {
                continue;
            };
            let s = Stmt::Assign(d, Rvalue::Intrinsic(Intrinsic::Math(op), args));
            crate::srclocs::push_stmt(f, bi, s, None);
            f.blocks[bi].term = Terminator::Goto(next);
        }
    }
    assert_valid(&q);
    q
}

/// The math operations left in `f`, in either form.
pub(in crate::numrep) fn math_ops(f: &Function) -> usize {
    let stmts = f.blocks.iter().flat_map(|b| &b.stmts);
    let in_stmts = stmts
        .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::Intrinsic(..))))
        .count();
    in_stmts + count_calls(f)
}

/// `f(args)` in the interpreter, as raw bits.
pub(super) fn call(p: &Program, args: &[u64]) -> Result<u64, Trap> {
    let mut i = Interp::new(p, MathHost);
    i.set_fuel(100_000);
    i.call_symbol("f", args)
}

fn narrowed(p: &Program) -> Program {
    let mut q = p.clone();
    run_program(&mut q);
    assert_valid(&q);
    q
}

fn local_ty_count(f: &Function, ty: Ty) -> usize {
    f.locals.iter().filter(|l| l.ty == ty).count()
}

/// Whether some statement still assigns local `l`.
fn assigned(f: &Function, l: Local) -> bool {
    f.blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .any(|s| matches!(s, Stmt::Assign(d, _) if d.local == l))
}

/// `f(n)`: `s = 0.0; for (k = 0.0; k < 1000.0; k += 1.0) s += k; return s + n`.
fn counter_program(start: f64, bound: f64) -> (Program, Local, Local) {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::F64], Ty::F64);
    let n = fb.param(0);
    let (s, k, c, t, u, r) = (
        fb.local(Ty::F64),
        fb.local(Ty::F64),
        fb.local(Ty::Bool),
        fb.local(Ty::F64),
        fb.local(Ty::F64),
        fb.local(Ty::F64),
    );
    let (entry, head, body, exit) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(entry, s, Rvalue::Use(float(0.0, Ty::F64)));
    fb.assign(entry, k, Rvalue::Use(float(start, Ty::F64)));
    fb.goto(entry, head);
    fb.assign(
        head,
        c,
        bin(BinOp::Lt, copy_local(k), float(bound, Ty::F64)),
    );
    fb.branch(head, c, body, exit);
    fb.assign(body, t, bin(BinOp::Add, copy_local(s), copy_local(k)));
    fb.assign(body, s, Rvalue::Use(copy_local(t)));
    fb.assign(body, u, bin(BinOp::Add, copy_local(k), float(1.0, Ty::F64)));
    fb.assign(body, k, Rvalue::Use(copy_local(u)));
    fb.goto(body, head);
    fb.assign(exit, r, bin(BinOp::Add, copy_local(s), copy_local(n)));
    fb.ret(exit, copy_local(r));
    pb.add(fb.finish());
    (as_intrinsics(pb.finish()), s, k)
}

#[test]
fn bounded_counters_and_their_sums_become_integers() {
    let (p, s, k) = counter_program(0.0, 1000.0);
    let q = narrowed(&p);
    let f = &q.funcs[0];
    assert!(!assigned(f, k), "the counter is narrowed");
    // `s` adds `k` in [0, 999] at most 1001 times (`counter`).
    assert!(!assigned(f, s), "the bounded sum is narrowed");
    assert!(
        local_ty_count(f, Ty::I32) >= 2,
        "counter and its increment are i32"
    );
    for n in [0.0, -0.0, 2.5, f64::NAN] {
        let a = [f64::to_bits(n)];
        assert_eq!(call(&p, &a), call(&q, &a), "f({n})");
    }
}

#[test]
fn counters_reaching_2_53_stay_doubles() {
    // k + 1 stops growing at 2^53 in doubles; an integer would not.
    let two_53 = 9_007_199_254_740_992.0;
    let (p, _, k) = counter_program(two_53 - 3.0, two_53 + 2.0);
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], k));
}

#[test]
fn fractional_steps_stay_doubles() {
    let (p, _, k) = counter_program(0.5, 10.0);
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], k));
}

/// `f(a: i64)`: `x = (a as f64 clamped to [-10, 10]) % 3`, then `g(x)` where `use_` builds the
/// use of `x` and returns the result.
fn remainder_program(use_: impl Fn(&mut FuncBuilder, BlockId, Local) -> Local) -> (Program, Local) {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::I64], Ty::F64);
    let a = fb.param(0);
    let (lo_ok, hi_ok, af, x) = (
        fb.local(Ty::Bool),
        fb.local(Ty::Bool),
        fb.local(Ty::F64),
        fb.local(Ty::F64),
    );
    let (entry, mid, body, out) = (fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(
        entry,
        lo_ok,
        bin(BinOp::Ge, copy_local(a), int(-10, Ty::I64)),
    );
    fb.branch(entry, lo_ok, mid, out);
    fb.assign(mid, hi_ok, bin(BinOp::Le, copy_local(a), int(10, Ty::I64)));
    fb.branch(mid, hi_ok, body, out);
    fb.assign(body, af, Rvalue::Cast(copy_local(a), Ty::F64));
    fb.assign(
        body,
        x,
        bin(BinOp::Rem, copy_local(af), float(3.0, Ty::F64)),
    );
    let r = use_(&mut fb, body, x);
    fb.ret(body, copy_local(r));
    fb.ret(out, float(0.5, Ty::F64));
    pb.add(fb.finish());
    (as_intrinsics(pb.finish()), x)
}

fn all_remainders_agree(p: &Program, q: &Program) {
    for a in -12i64..=12 {
        let args = [a as u64];
        assert_eq!(call(p, &args), call(q, &args), "f({a})");
    }
}

#[test]
fn negative_zero_returned_keeps_the_double() {
    // -3 % 3 is -0, and returning it shows it.
    let (p, x) = remainder_program(|_, _, x| x);
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], x));
    all_remainders_agree(&p, &q);
}

#[test]
fn negative_zero_that_no_read_sees_is_narrowed() {
    // (x % 3) + 1 cannot be -0 and does not show x's sign: x becomes an integer.
    let (p, x) = remainder_program(|fb, b, x| {
        let y = fb.local(Ty::F64);
        fb.assign(b, y, bin(BinOp::Add, copy_local(x), float(1.0, Ty::F64)));
        y
    });
    let q = narrowed(&p);
    assert!(!assigned(&q.funcs[0], x));
    all_remainders_agree(&p, &q);
}

#[test]
fn negative_zero_seen_by_a_division_keeps_the_double() {
    // 1 / (x % 3) is -Infinity for -0.
    let (p, x) = remainder_program(|fb, b, x| {
        let y = fb.local(Ty::F64);
        fb.assign(b, y, bin(BinOp::Div, float(1.0, Ty::F64), copy_local(x)));
        y
    });
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], x));
    all_remainders_agree(&p, &q);
}

#[test]
fn remainders_that_may_be_nan_stay_doubles() {
    // a % (a + 0.0) is NaN for a = 0.
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::I32], Ty::Bool);
    let a = fb.param(0);
    let (af, x, c) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::Bool));
    let b = fb.block();
    fb.assign(b, af, Rvalue::Cast(copy_local(a), Ty::F64));
    fb.assign(b, x, bin(BinOp::Rem, copy_local(af), copy_local(af)));
    fb.assign(b, c, bin(BinOp::Eq, copy_local(x), copy_local(x)));
    fb.ret(b, copy_local(c));
    pb.add(fb.finish());
    let p = as_intrinsics(pb.finish());
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], x));
    for v in [0i32, 1, -5] {
        assert_eq!(call(&p, &[v as u32 as u64]), call(&q, &[v as u32 as u64]));
    }
}

/// `f(a: i32)`: `x = trunc(a as f64)`, then `x < 2^40 ? x : -1` through a branch.
fn rounding_program() -> Program {
    let mut pb = ProgramBuilder::new();
    let trunc = pb.ext("velt_math_trunc", &[Ty::F64], Ty::F64, false);
    let mut fb = FuncBuilder::export("f", &[Ty::I32], Ty::F64);
    let a = fb.param(0);
    let (af, x, c) = (fb.local(Ty::F64), fb.local(Ty::F64), fb.local(Ty::Bool));
    let b0 = fb.block();
    fb.assign(b0, af, Rvalue::Cast(copy_local(a), Ty::F64));
    let b1 = fb.call(b0, Callee::Extern(trunc), vec![copy_local(af)], Some(x));
    fb.assign(
        b1,
        c,
        bin(BinOp::Lt, copy_local(x), float(1099511627776.0, Ty::F64)),
    );
    let (yes, no) = (fb.block(), fb.block());
    fb.branch(b1, c, yes, no);
    fb.ret(yes, copy_local(x));
    fb.ret(no, float(-1.0, Ty::F64));
    pb.add(fb.finish());
    as_intrinsics(pb.finish())
}

#[test]
fn facts_fold_rounding_calls_and_decided_branches() {
    let p = rounding_program();
    let q = narrowed(&p);
    let f = &q.funcs[0];
    assert_eq!(math_ops(f), 0, "trunc of a whole number is the number");
    assert!(
        !f.blocks
            .iter()
            .any(|b| matches!(b.term, Terminator::Branch { .. })),
        "an int32 is always below 2^40"
    );
    for v in [0i32, -7, i32::MAX, i32::MIN] {
        assert_eq!(call(&p, &[v as u32 as u64]), call(&q, &[v as u32 as u64]));
    }
}

#[test]
fn sums_that_may_pass_2_53_stay_doubles() {
    // 10^9 additions of up to 10^9 - 1.
    let (p, s, _) = counter_program(0.0, 1e9);
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], s), "the sum stays a double");
}

#[test]
fn report_lists_unnarrowed_named_locals_in_loops() {
    let (mut p, s, _) = counter_program(0.0, 1e9);
    p.funcs[0].locals[s.0 as usize].name = Some("s".into());
    let env = Env::of(&p.externs, &p.funcs, &p.aggs, &p.statics);
    let r = unnarrowed(&env, &p.funcs[0]);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].name, "s");
    assert!(r[0].reason.contains("2^53"), "{}", r[0].reason);
}

/// `f(a: i64)`: 1.0 when `a < below && a <= at_most`, 2.0 when only `a < below`, else `a` as a
/// double (which makes `a` a tracked value).
fn strict_below_program(below: i64, at_most: i64) -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::I64], Ty::F64);
    let a = fb.param(0);
    let (af, c, d) = (fb.local(Ty::F64), fb.local(Ty::Bool), fb.local(Ty::Bool));
    let (entry, inner, one, two, out) =
        (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(entry, af, Rvalue::Cast(copy_local(a), Ty::F64));
    fb.assign(
        entry,
        c,
        bin(BinOp::Lt, copy_local(a), int(below as i128, Ty::I64)),
    );
    fb.branch(entry, c, inner, out);
    fb.assign(
        inner,
        d,
        bin(BinOp::Le, copy_local(a), int(at_most as i128, Ty::I64)),
    );
    fb.branch(inner, d, one, two);
    fb.ret(one, float(1.0, Ty::F64));
    fb.ret(two, float(2.0, Ty::F64));
    fb.ret(out, copy_local(af));
    pb.add(fb.finish());
    as_intrinsics(pb.finish())
}

#[test]
fn strict_integer_comparisons_past_2_53_keep_the_integers_in_between() {
    // `a < 2^60` allows `a = 2^60 - 1`, above the double just below 2^60 (2^60 - 128); and
    // `a < -2^53` allows `-2^53 - 1`, above the double just below -2^53 (-2^53 - 2).
    let two_60 = 1i64 << 60;
    let two_53 = 1i64 << 53;
    for (below, at_most, a) in [
        (two_60, two_60 - 128, two_60 - 1),
        (-two_53, -two_53 - 2, -two_53 - 1),
    ] {
        let p = strict_below_program(below, at_most);
        let q = narrowed(&p);
        let args = [a as u64];
        assert_eq!(call(&p, &args), Ok(2.0f64.to_bits()), "f({a}) before");
        assert_eq!(call(&q, &args), Ok(2.0f64.to_bits()), "f({a}) after");
    }
}

#[test]
fn a_conversion_bounded_by_2_53_does_not_bound_the_integer() {
    // `a >= 0 && (a as f64) <= 2^53 && a <= 2^53`: `2^53 + 1` converts to 2^53, so the last
    // test is not implied.
    let two_53 = 1i128 << 53;
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::I64], Ty::F64);
    let a = fb.param(0);
    let (c0, x, c1, d) = (
        fb.local(Ty::Bool),
        fb.local(Ty::F64),
        fb.local(Ty::Bool),
        fb.local(Ty::Bool),
    );
    let (entry, mid, inner, one, two, out) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    fb.assign(entry, c0, bin(BinOp::Ge, copy_local(a), int(0, Ty::I64)));
    fb.branch(entry, c0, mid, out);
    fb.assign(mid, x, Rvalue::Cast(copy_local(a), Ty::F64));
    fb.assign(
        mid,
        c1,
        bin(BinOp::Le, copy_local(x), float(two_53 as f64, Ty::F64)),
    );
    fb.branch(mid, c1, inner, out);
    fb.assign(
        inner,
        d,
        bin(BinOp::Le, copy_local(a), int(two_53, Ty::I64)),
    );
    fb.branch(inner, d, one, two);
    fb.ret(one, float(1.0, Ty::F64));
    fb.ret(two, float(2.0, Ty::F64));
    fb.ret(out, float(0.0, Ty::F64));
    pb.add(fb.finish());
    let p = as_intrinsics(pb.finish());
    let q = narrowed(&p);
    for a in [two_53 as i64 - 1, two_53 as i64, two_53 as i64 + 1] {
        let args = [a as u64];
        assert_eq!(call(&p, &args), call(&q, &args), "f({a})");
    }
    assert_eq!(
        call(&q, &[(two_53 as i64 + 1) as u64]),
        Ok(2.0f64.to_bits())
    );
}

/// `f(a)`: `((a >> 2) as f64) % 7.0` for `a: u64` (whole, up to 2^62: past 2^53), or with
/// `a: i64` (`a as f64`, which may be negative).
fn remainder_of_whole_program(signed: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    let ty = if signed { Ty::I64 } else { Ty::U64 };
    let mut fb = FuncBuilder::export("f", &[ty], Ty::F64);
    let a = fb.param(0);
    let (s, af, x) = (fb.local(ty), fb.local(Ty::F64), fb.local(Ty::F64));
    let b = fb.block();
    if signed {
        fb.assign(b, s, Rvalue::Use(copy_local(a)));
    } else {
        fb.assign(b, s, bin(BinOp::UShr, copy_local(a), int(2, Ty::U64)));
    }
    fb.assign(b, af, Rvalue::Cast(copy_local(s), Ty::F64));
    fb.assign(b, x, bin(BinOp::Rem, copy_local(af), float(7.0, Ty::F64)));
    fb.ret(b, copy_local(x));
    pb.add(fb.finish());
    as_intrinsics(pb.finish())
}

fn float_remainders(f: &Function) -> usize {
    f.blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter(|s| {
            matches!(s, Stmt::Assign(d, Rvalue::Binary(BinOp::Rem, ..))
                if f.locals[d.local.0 as usize].ty == Ty::F64)
        })
        .count()
}

#[test]
fn remainders_of_whole_non_negative_doubles_use_integers() {
    let p = remainder_of_whole_program(false);
    let q = narrowed(&p);
    assert_eq!(float_remainders(&q.funcs[0]), 0);
    for a in [
        0u64,
        1,
        6,
        7,
        29,
        1 << 55,
        u64::MAX,
        u64::MAX - 5,
        (1 << 54) + 3,
    ] {
        assert_eq!(call(&p, &[a]), call(&q, &[a]), "f({a})");
    }
}

#[test]
fn remainders_of_doubles_that_may_be_negative_stay_doubles() {
    // -7 % 7 is -0, which the integer remainder is not.
    let p = remainder_of_whole_program(true);
    let q = narrowed(&p);
    assert_eq!(float_remainders(&q.funcs[0]), 1);
    for a in [-7i64, -8, 0, 7, i64::MIN] {
        assert_eq!(call(&p, &[a as u64]), call(&q, &[a as u64]), "f({a})");
    }
}

/// How `formatted_program` computes the `x` it prints from `a as f64`.
#[derive(Clone, Copy)]
enum Printed {
    /// `a as f64`: whole, never `-0`.
    Whole,
    /// `a as f64 * 0.5`: not whole.
    Half,
    /// `a as f64 * 0`: whole, `-0` for a negative `a`.
    Zero,
}

/// `f(a: i32)`: `console.log(x)` of `x` (`Printed`) through std's `numberWrite`, with its twins
/// `wholeNumberWrite` and the integer `intWrite` in the program (bodies left empty: only the
/// calls matter).
fn formatted_program(x_is: Printed) -> Program {
    formatted(x_is, true)
}

/// `formatted_program`, with `intWrite` in the program or not (`wholeNumberWrite` always is: it
/// is in `numberWrite`'s module, and `numberWrite` calls it).
fn formatted(x_is: Printed, with_int: bool) -> Program {
    let mut pb = ProgramBuilder::new();
    // `f` is the first function, as `callees` reads it; the hooks follow it.
    let f_id = pb.reserve();
    let mut hooks = Vec::new();
    let int_write = (velt_common::std_hook!(int_write), Ty::I64);
    let float_writers = [
        (velt_common::std_hook!(number_write), Ty::F64),
        (velt_common::std_hook!(whole_number_write), Ty::I64),
    ];
    for (hook, ty) in float_writers
        .into_iter()
        .chain(with_int.then_some(int_write))
    {
        let symbol = velt_vir::mangle::mangle(hook);
        let mut h = FuncBuilder::internal(&symbol, &[Ty::U32, ty, Ty::U8], Ty::Unit);
        let mut b = h.block();
        if hook == velt_common::std_hook!(number_write) {
            // `wholeNumberWrite`, added next.
            let whole = velt_vir::vir::FuncId(2);
            let args = vec![int(1, Ty::U32), int(0, Ty::I64), int(10, Ty::U8)];
            b = h.call(b, Callee::Func(whole), args, None);
        }
        h.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
        hooks.push((symbol, pb.add(h.finish())));
    }
    let number_write = velt_vir::mangle::mangle(velt_common::std_hook!(number_write));
    let write = hooks
        .iter()
        .find(|(symbol, _)| *symbol == number_write)
        .map(|&(_, id)| id)
        .expect("numberWrite is in the program");
    let mut f = FuncBuilder::export("f", &[Ty::I32], Ty::Unit);
    let a = f.param(0);
    let (af, x) = (f.local(Ty::F64), f.local(Ty::F64));
    let b0 = f.block();
    f.assign(b0, af, Rvalue::Cast(copy_local(a), Ty::F64));
    let value = match x_is {
        Printed::Whole => Rvalue::Use(copy_local(af)),
        Printed::Half => bin(BinOp::Mul, copy_local(af), float(0.5, Ty::F64)),
        Printed::Zero => bin(BinOp::Mul, copy_local(af), float(0.0, Ty::F64)),
    };
    f.assign(b0, x, value);
    let args = vec![int(1, Ty::U32), copy_local(x), int(10, Ty::U8)];
    let b1 = f.call(b0, Callee::Func(write), args, None);
    f.ret(b1, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
    pb.set(f_id, f.finish());
    as_intrinsics(pb.finish())
}

/// The functions `p`'s first function calls, by symbol.
fn callees(p: &Program) -> Vec<String> {
    p.funcs[0]
        .blocks
        .iter()
        .filter_map(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Func(id),
                ..
            } => Some(p.funcs[id.0 as usize].symbol.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn whole_numbers_format_through_the_integer_formatters() {
    let int_write = velt_vir::mangle::mangle(velt_common::std_hook!(int_write));
    let number_write = velt_vir::mangle::mangle(velt_common::std_hook!(number_write));
    let q = narrowed(&formatted_program(Printed::Whole));
    assert_eq!(callees(&q), [int_write]);
    let q = narrowed(&formatted_program(Printed::Half));
    assert_eq!(callees(&q), std::slice::from_ref(&number_write));
    // `console.log` prints `-0` as `-0`, which the integer cannot.
    let q = narrowed(&formatted_program(Printed::Zero));
    assert_eq!(callees(&q), [number_write]);
}

/// `numberWrite` holds no integer writer: a program that prints only `number`s has no `intWrite`
/// to switch to, and writes a whole number by `wholeNumberWrite`, of `x as i64`.
#[test]
fn a_whole_number_takes_the_whole_number_writer_without_the_integer_one() {
    let whole = velt_vir::mangle::mangle(velt_common::std_hook!(whole_number_write));
    let number_write = velt_vir::mangle::mangle(velt_common::std_hook!(number_write));
    let q = narrowed(&formatted(Printed::Whole, false));
    assert_eq!(callees(&q), [whole]);
    // Passed `x as i64`, as the integer twin is.
    let casts = (q.funcs[0].blocks.iter().flat_map(|b| &b.stmts))
        .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::Cast(_, Ty::I64))))
        .count();
    assert_eq!(casts, 1, "{:?}", q.funcs[0]);
    let q = narrowed(&formatted(Printed::Half, false));
    assert_eq!(callees(&q), std::slice::from_ref(&number_write));
    let q = narrowed(&formatted(Printed::Zero, false));
    assert_eq!(callees(&q), [number_write]);
}

/// In a debug build a whole number's writer doesn't depend on what else the program prints.
#[test]
fn a_debug_build_writes_whole_numbers_the_same_with_and_without_the_integer_writer() {
    let whole = velt_vir::mangle::mangle(velt_common::std_hook!(whole_number_write));
    for with_int in [true, false] {
        let mut p = formatted(Printed::Whole, with_int);
        crate::optimize(&mut p, crate::OptLevel::None);
        assert_eq!(callees(&p), std::slice::from_ref(&whole), "{with_int}");
    }
}

/// A debug build switches only to a twin the float formatter calls itself, each by its lock mode: a
/// program with `numberPush` has `intPush` or not, by what else it does.
#[test]
fn a_debug_build_switches_only_to_twins_the_formatter_calls() {
    use velt_common::std_hook;
    let mangled = velt_vir::mangle::mangle;
    let calls = [
        (std_hook!(number_write), Some(std_hook!(whole_number_write))),
        (std_hook!(float_push), Some(std_hook!(int_push))),
        (std_hook!(float_text), Some(std_hook!(int_text))),
        (std_hook!(number_push), None),
        (std_hook!(number_text), None),
        (std_hook!(int_write), None),
        (std_hook!(whole_number_write), None),
        (std_hook!(int_push), None),
        (std_hook!(int_text), None),
    ];
    let id = |hook| calls.iter().position(|(h, _)| *h == hook).unwrap() as u32;
    let program = |bodies: bool| {
        let mut pb = ProgramBuilder::new();
        // Each in a lock mode as well, which calls the plain twin: the twin of the mode is another
        // function's.
        for mode in ["", "_LA"] {
            for (hook, calls) in calls {
                let symbol = format!("{}{mode}", mangled(hook));
                let mut h = FuncBuilder::internal(&symbol, &[], Ty::Unit);
                let mut b = h.block();
                if let Some(twin) = calls.filter(|_| bodies) {
                    b = h.call(
                        b,
                        Callee::Func(velt_vir::vir::FuncId(id(twin))),
                        vec![],
                        None,
                    );
                }
                h.ret(b, Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit));
                pb.add(h.finish());
            }
        }
        pb.finish()
    };
    let twins = |p: &Program, kept: &crate::KeptCalls| -> Vec<_> {
        let pairs = super::print::own_pairs(&p.funcs, kept);
        pairs.iter().map(|f| f.names(&p.funcs)).collect()
    };
    let own: Vec<_> = (calls.iter())
        .filter_map(|(float, twin)| Some((mangled(float), mangled((*twin)?))))
        .collect();
    assert_eq!(twins(&program(true), &Default::default()), own);
    // A formatter kept from an earlier build has no body here, but says what it calls.
    let p = program(false);
    assert_eq!(twins(&p, &Default::default()), []);
    let calls = own.iter().map(|(f, t)| (f.clone(), vec![t.clone()]));
    let kept = crate::KeptCalls {
        calls: calls.collect(),
        ..Default::default()
    };
    assert_eq!(twins(&p, &kept), own);
}

/// `f(p: f64, n: u32 or u64)`: `k = 0; while (p < 1e18) { i = k as u64; t = i; if (!(t < n))
/// return -1; k = k + 1; p = p + 1 }; return k`. The loop runs any number of times; only the
/// index test bounds `k`.
fn index_bounded_program(len_ty: Ty) -> (Program, Local) {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[Ty::F64, len_ty], Ty::F64);
    let (p, n) = (fb.param(0), fb.param(1));
    let (len, k, c, i, t, ok, u, q) = (
        fb.local(Ty::U64),
        fb.local(Ty::F64),
        fb.local(Ty::Bool),
        fb.local(Ty::U64),
        fb.local(Ty::U64),
        fb.local(Ty::Bool),
        fb.local(Ty::F64),
        fb.local(Ty::F64),
    );
    let (entry, head, check, body, fail, exit) = (
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
        fb.block(),
    );
    if len_ty == Ty::U64 {
        fb.assign(entry, len, Rvalue::Use(copy_local(n)));
    } else {
        fb.assign(entry, len, Rvalue::Cast(copy_local(n), Ty::U64));
    }
    fb.assign(entry, k, Rvalue::Use(float(0.0, Ty::F64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(p), float(1e18, Ty::F64)));
    fb.branch(head, c, check, exit);
    fb.assign(check, i, Rvalue::Cast(copy_local(k), Ty::U64));
    // The test is a block later, through a copy, as lowering leaves an index.
    let mid = fb.block();
    fb.goto(check, mid);
    fb.assign(mid, t, Rvalue::Use(copy_local(i)));
    fb.assign(mid, ok, bin(BinOp::Lt, copy_local(t), copy_local(len)));
    fb.branch(mid, ok, body, fail);
    fb.assign(body, u, bin(BinOp::Add, copy_local(k), float(1.0, Ty::F64)));
    fb.assign(body, k, Rvalue::Use(copy_local(u)));
    fb.assign(body, q, bin(BinOp::Add, copy_local(p), float(1.0, Ty::F64)));
    fb.assign(body, p, Rvalue::Use(copy_local(q)));
    fb.goto(body, head);
    fb.ret(fail, float(-1.0, Ty::F64));
    fb.ret(exit, copy_local(k));
    pb.add(fb.finish());
    (as_intrinsics(pb.finish()), k)
}

#[test]
fn an_index_test_bounds_the_double_it_converts() {
    // `k as u64 < n` with `n < 2^32`: `k` stays below 2^32, so `k + 1` is an integer.
    let (p, k) = index_bounded_program(Ty::U32);
    let q = narrowed(&p);
    assert!(!assigned(&q.funcs[0], k), "k is narrowed");
    for (x, n) in [(0.0, 5u64), (1e18 - 3.0, 10), (-20.0, 7), (f64::NAN, 3)] {
        let args = [x.to_bits(), n];
        assert_eq!(call(&p, &args), call(&q, &args), "f({x}, {n})");
    }
    // A `u64` length bounds nothing below 2^53.
    let (p, k) = index_bounded_program(Ty::U64);
    let q = narrowed(&p);
    assert!(assigned(&q.funcs[0], k), "k stays a double");
}

#[test]
fn a_counter_used_as_an_index_is_64_bits() {
    // `k as u64` at every access: an `i64` `k` needs no sign extension there.
    let (mut p, _, k) = counter_program(0.0, 1000.0);
    let f = &mut p.funcs[0];
    let idx = Local(f.locals.len() as u32);
    f.locals.push(LocalDecl::new(Ty::U64, None));
    let body = f
        .blocks
        .iter()
        .position(|b| {
            b.stmts.iter().any(
                |s| matches!(s, Stmt::Assign(d, Rvalue::Use(Operand::Copy(_))) if d.local == k),
            )
        })
        .expect("the step");
    f.blocks[body].stmts.insert(
        0,
        Stmt::Assign(Place::local(idx), Rvalue::Cast(copy_local(k), Ty::U64)),
    );
    f.locs.clear();
    f.locals[k.0 as usize].name = Some("k".into());
    let q = narrowed(&p);
    let twins: Vec<Ty> = q.funcs[0]
        .locals
        .iter()
        .filter(|l| l.name.as_deref() == Some("k") && l.ty != Ty::F64)
        .map(|l| l.ty)
        .collect();
    assert_eq!(twins, [Ty::I64]);
}
