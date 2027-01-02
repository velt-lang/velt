//! Unit tests for `box_parts` on hand-built VIR: each program runs in the interpreter, with a
//! heap that counts, before and after the pass.

use super::*;
use crate::interp::{Host, Interp, Memory, Trap};
use crate::testkit::builder::{
    bin, copy_local, copy_place, deref, int, FuncBuilder, ProgramBuilder,
};
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Ty::*;
use velt_vir::vir::{AggId, ExternFn, ExternId};

/// A heap that counts the objects made and those not released.
#[derive(Default)]
struct Heap {
    made: u64,
    live: i64,
}

impl Host for Heap {
    fn call(&mut self, ext: &ExternFn, args: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        match ext.symbol.as_str() {
            "velt_heap_alloc" => {
                self.made += 1;
                self.live += 1;
                mem.alloc_heap(args[0], args[1])
            }
            "velt_heap_free" => {
                self.live -= 1;
                Ok(0)
            }
            _ => Ok(0),
        }
    }
}

struct Env {
    pb: ProgramBuilder,
    alloc: ExternId,
    free: ExternId,
    /// An opaque call that is given a pointer.
    keep: ExternId,
    pair: AggId,
}

fn env() -> Env {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[U64, U64], Ptr, false);
    let free = pb.ext("velt_heap_free", &[Ptr, U64, U64], Unit, false);
    let keep = pb.ext("keep", &[Ptr], Unit, false);
    let pair = pb.agg("[i64, i64]", 16, 8, &[(I64, 0), (I64, 8)]);
    Env {
        pb,
        alloc,
        free,
        keep,
        pair,
    }
}

impl Env {
    /// A counted `[x, y]` as lowering makes one: its pointer and the block it continues in.
    fn pair(&self, fb: &mut FuncBuilder, b: BlockId, x: Operand, y: Operand) -> (Local, BlockId) {
        let (h, p) = (fb.local(Ptr), fb.local(Ptr));
        let args = vec![int(24, U64), int(8, U64)];
        let b = fb.call(b, Callee::Extern(self.alloc), args, Some(h));
        fb.push(b, Stmt::Assign(deref(h, U64), Rvalue::Use(int(1, U64))));
        fb.assign(b, p, bin(BinOp::PtrAdd, copy_local(h), int(8, I64)));
        let whole = deref(p, Ty::Agg(self.pair));
        fb.push(
            b,
            Stmt::Assign(whole, Rvalue::Aggregate(self.pair, vec![x, y])),
        );
        (p, b)
    }

    fn part(&self, p: Local, k: u32) -> Operand {
        copy_place(Place {
            local: p,
            proj: [Proj::Deref(Ty::Agg(self.pair)), Proj::Field(k)].into(),
        })
    }

    /// `main(n)`: `p = maker(n); r = p[0] * 10 + p[1]`, `p` given to `keep` when `kept`, and
    /// released.
    fn program(mut self, maker: FuncBuilder, kept: bool) -> Program {
        let maker = self.pb.add(maker.finish());
        let mut fb = FuncBuilder::export("main", &[I64], I64);
        let n = fb.param(0);
        let (p, t, r, h) = (fb.local(Ptr), fb.local(I64), fb.local(I64), fb.local(Ptr));
        let b = fb.block();
        let mut b = fb.call(b, Callee::Func(maker), vec![copy_local(n)], Some(p));
        if kept {
            b = fb.call(b, Callee::Extern(self.keep), vec![copy_local(p)], None);
        }
        fb.assign(b, t, bin(BinOp::Mul, self.part(p, 0), int(10, I64)));
        fb.assign(b, r, bin(BinOp::Add, copy_local(t), self.part(p, 1)));
        fb.assign(b, h, bin(BinOp::PtrAdd, copy_local(p), int(-8, I64)));
        let args = vec![copy_local(h), int(24, U64), int(8, U64)];
        let b = fb.call(b, Callee::Extern(self.free), args, None);
        fb.ret(b, copy_local(r));
        self.pb.add(fb.finish());
        self.pb.finish()
    }
}

/// `main(n)`'s result and how many objects it made; none is left.
fn run_main(p: &Program, n: u64) -> (u64, u64) {
    let mut interp = Interp::new(p, Heap::default());
    let r = interp.call_symbol("main", &[n]).expect("program runs");
    assert_eq!(interp.host.live, 0, "{p}");
    (r, interp.host.made)
}

/// The program after the pass.
fn passed(original: &Program) -> Program {
    let mut p = original.clone();
    let allocator = Allocator::find(&p, &[]).expect("the allocator");
    let parts = copies(&mut p, |_| true);
    let aggs = p.aggs.clone();
    for f in &mut p.funcs {
        run(&aggs, allocator, &parts, f);
    }
    assert_valid(&p);
    p
}

/// Checks that the pass keeps the results for `n` in 0..4, and that `main` then makes `objects`.
fn check(original: &Program, objects: u64) {
    let p = passed(original);
    for n in 0..4 {
        let (want, made) = run_main(original, n);
        assert_eq!(made, 1);
        assert_eq!(run_main(&p, n), (want, objects), "{p}");
    }
}

/// `if (n < 2) return [n, 1]; return [2, n]`.
fn two_ways(env: &Env) -> FuncBuilder {
    let mut fb = FuncBuilder::export("maker", &[I64], Ptr);
    let n = fb.param(0);
    let c = fb.local(Bool);
    let b = fb.block();
    let (one, two) = (fb.block(), fb.block());
    fb.assign(b, c, bin(BinOp::Lt, copy_local(n), int(2, I64)));
    fb.branch(b, c, one, two);
    let (p, one) = env.pair(&mut fb, one, copy_local(n), int(1, I64));
    fb.ret(one, copy_local(p));
    let (p, two) = env.pair(&mut fb, two, int(2, I64), copy_local(n));
    fb.ret(two, copy_local(p));
    fb
}

#[test]
fn a_caller_that_reads_the_parts_makes_no_object() {
    let env = env();
    let maker = two_ways(&env);
    check(&env.program(maker, false), 0);
}

#[test]
fn a_caller_that_keeps_the_object_calls_the_function_as_before() {
    let env = env();
    let maker = two_ways(&env);
    let original = env.program(maker, true);
    check(&original, 1);
    let p = passed(&original);
    let text = |p: &Program| format!("{:?}", p.funcs[1]);
    assert_eq!(text(&p), text(&original));
}

/// The object is changed after it was made, through another name of it.
#[test]
fn a_part_changed_before_the_return() {
    let env = env();
    let mut fb = FuncBuilder::export("maker", &[I64], Ptr);
    let n = fb.param(0);
    let q = fb.local(Ptr);
    let b = fb.block();
    let (p, b) = env.pair(&mut fb, b, copy_local(n), int(1, I64));
    fb.assign(b, q, bin(BinOp::PtrAdd, copy_local(p), int(8, I64)));
    let sum = bin(BinOp::Add, env.part(p, 1), copy_local(n));
    fb.push(b, Stmt::Assign(deref(q, I64), sum));
    fb.ret(b, copy_local(p));
    check(&env.program(fb, false), 0);
}

/// What the function does with an object before it returns it, and that it is left alone then.
fn left_alone(f: impl Fn(&Env, &mut FuncBuilder, BlockId, Local) -> (BlockId, Local)) {
    let env = env();
    let mut fb = FuncBuilder::export("maker", &[I64], Ptr);
    let n = fb.param(0);
    let b = fb.block();
    let (p, b) = env.pair(&mut fb, b, copy_local(n), int(1, I64));
    let (b, p) = f(&env, &mut fb, b, p);
    fb.ret(b, copy_local(p));
    let original = env.program(fb, false);
    let mut p = original.clone();
    assert!(copies(&mut p, |_| true).iter().all(Option::is_none), "{p}");
    assert_eq!(p.funcs.len(), original.funcs.len());
}

#[test]
fn an_object_the_function_uses_otherwise_stays() {
    // Given to other code.
    left_alone(|env, fb, b, p| {
        let args = vec![copy_local(p)];
        (fb.call(b, Callee::Extern(env.keep), args, None), p)
    });
    // Counted up: another reference is kept somewhere.
    left_alone(|_, fb, b, p| {
        let h = fb.local(Ptr);
        fb.assign(b, h, bin(BinOp::PtrAdd, copy_local(p), int(-8, I64)));
        fb.push(b, Stmt::Assign(deref(h, U64), Rvalue::Use(int(2, U64))));
        (b, p)
    });
    // Compared.
    left_alone(|_, fb, b, p| {
        let c = fb.local(Bool);
        fb.assign(b, c, bin(BinOp::Eq, copy_local(p), int(0, Ptr)));
        (b, p)
    });
    // Stored in itself.
    left_alone(|_, fb, b, p| {
        let q = fb.local(Ptr);
        fb.assign(b, q, bin(BinOp::PtrAdd, copy_local(p), int(8, I64)));
        fb.push(b, Stmt::Assign(deref(q, Ptr), Rvalue::Use(copy_local(p))));
        (b, p)
    });
    // One object made after another: which one is returned is known only at run time.
    left_alone(|env, fb, b, p| {
        let (q, b) = env.pair(fb, b, int(7, I64), int(8, I64));
        let (r, c) = (fb.local(Ptr), fb.local(Bool));
        let n = fb.param(0);
        let (first, second, end) = (fb.block(), fb.block(), fb.block());
        fb.assign(b, c, bin(BinOp::Lt, copy_local(n), int(2, I64)));
        fb.branch(b, c, first, second);
        fb.assign(first, r, Rvalue::Use(copy_local(p)));
        fb.goto(first, end);
        fb.assign(second, r, Rvalue::Use(copy_local(q)));
        fb.goto(second, end);
        (end, r)
    });
}

/// A function that returns what it was given makes nothing.
#[test]
fn a_param_that_is_returned_is_no_new_object() {
    let env = env();
    let mut fb = FuncBuilder::export("maker", &[Ptr, I64], Ptr);
    let (given, n) = (fb.param(0), fb.param(1));
    let (r, c) = (fb.local(Ptr), fb.local(Bool));
    let b = fb.block();
    let (new, old, end) = (fb.block(), fb.block(), fb.block());
    fb.assign(b, c, bin(BinOp::Lt, copy_local(n), int(2, I64)));
    fb.branch(b, c, new, old);
    let (p, new) = env.pair(&mut fb, new, copy_local(n), int(1, I64));
    fb.assign(new, r, Rvalue::Use(copy_local(p)));
    fb.goto(new, end);
    fb.assign(old, r, Rvalue::Use(copy_local(given)));
    fb.goto(old, end);
    fb.ret(end, copy_local(r));
    let f = fb.finish();
    let allocator = Allocator {
        alloc: env.alloc,
        free: env.free,
        changing: &[],
    };
    let aggs = env.pb.finish().aggs;
    assert!(copy_of(&aggs, allocator, &f).is_none());
}
