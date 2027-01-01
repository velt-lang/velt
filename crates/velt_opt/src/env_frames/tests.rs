//! Unit tests of the environments that move into a frame, on hand-built VIR: each program runs in
//! the interpreter, with a heap, before and after the pass.

use super::*;
use crate::interp::{Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{AggId, ExternFn, Proj};

/// What a program of [`program`] does beside making, calling and dropping an environment.
#[derive(Clone, Copy, Debug, PartialEq)]
enum With {
    Nothing,
    /// A second reference is taken, and both are dropped.
    CountedTwice,
    /// The code counts its environment up and down.
    CountedByCode,
    /// The environment of the round before is read after the next is made.
    ReadAfterNext,
    /// The function gives the environment to an extern.
    Kept,
    /// The closure's code does.
    KeptByCode,
    /// The function stores it in memory it was given.
    Stored,
    /// It may be the one made here or another.
    OneOfTwo,
    /// Its header gets another drop function.
    DropReplaced,
    /// It is larger than what moves into a frame.
    Large,
}

/// A heap that says what is alive, and a thread some drops deep.
#[derive(Default)]
struct Heap {
    live: i64,
    allocs: u64,
    depth: u64,
    said: Vec<String>,
}

impl crate::interp::Host for Heap {
    fn call(&mut self, ext: &ExternFn, args: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        match ext.symbol.as_str() {
            "velt_heap_alloc" => {
                self.live += 1;
                self.allocs += 1;
                return mem.alloc_heap(args[0], args[1]);
            }
            "velt_heap_free" => self.live -= 1,
            "depth" => return Ok(self.depth),
            // Nothing of an address, which differs.
            "keep" => self.said.push("keep".into()),
            other => self.said.push(format!("{other}{args:?}")),
        }
        Ok(0)
    }
}

/// `(*p as agg).n`
fn part(p: Local, agg: AggId, n: u32) -> Place {
    Place {
        local: p,
        proj: [Proj::Deref(Ty::Agg(agg)), Proj::Field(n)].into(),
    }
}

/// `main(n, cell)` makes, calls and drops an environment in each of `n` rounds, which captured the
/// round's number, and gives the sum of what the calls gave: the captured number and one.
fn program(with: With) -> Program {
    let mut pb = ProgramBuilder::new();
    let alloc = pb.ext("velt_heap_alloc", &[Ty::U64, Ty::U64], Ty::Ptr, false);
    let free = pb.ext(
        "velt_heap_free",
        &[Ty::Ptr, Ty::U64, Ty::U64],
        Ty::Unit,
        false,
    );
    let dropped = pb.ext("dropped", &[Ty::I64], Ty::Unit, false);
    let queued = pb.ext("queued", &[Ty::U64], Ty::Unit, false);
    let depth = pb.ext("depth", &[], Ty::U64, false);
    let keep = pb.ext("keep", &[Ty::Ptr], Ty::Unit, false);
    let env_size = if with == With::Large { 512 } else { 32 };
    let header = [(Ty::Ptr, 0), (Ty::Ptr, 8), (Ty::Ptr, 16), (Ty::I64, 24)];
    let env = pb.agg("env", env_size, 8, &header);
    let size = || int(i128::from(env_size) + 8, Ty::U64);
    let unit = || Operand::Const(Const::Unit, Ty::Unit);
    let word = |p| deref(p, Ty::U64);

    let queue_name = velt_vir::mangle::mangle(velt_common::std_hook!(drop_queue));
    let mut fb = FuncBuilder::internal(&queue_name, &[Ty::U64, Ty::U64], Ty::Unit);
    let b = fb.block();
    let args = vec![int(0, Ty::U64)];
    let b = fb.call(b, Callee::Extern(queued), args, None);
    fb.ret(b, unit());
    let queue = pb.add(fb.finish());

    let mut drop_fn = |name: &str| {
        let id = pb.reserve();
        let mut fb = FuncBuilder::internal(name, &[Ty::Ptr], Ty::Unit);
        let e = fb.param(0);
        let (block, n, one) = (fb.local(Ty::Ptr), fb.local(Ty::U64), fb.local(Ty::Bool));
        let (d, deep) = (fb.local(Ty::U64), fb.local(Ty::Bool));
        let (value, glue) = (fb.local(Ty::U64), fb.local(Ty::U64));
        let (less, back) = (fb.local(Ty::U64), fb.local(Ty::Ptr));
        let entry = fb.block();
        let (last, down, out) = (fb.block(), fb.block(), fb.block());
        let back_by = |e| bin(BinOp::PtrAdd, copy_local(e), int(-8, Ty::I64));
        fb.assign(entry, block, back_by(e));
        fb.assign(entry, n, Rvalue::Use(copy_place(word(block))));
        fb.assign(entry, one, bin(BinOp::Eq, copy_local(n), int(1, Ty::U64)));
        fb.branch(entry, one, last, down);
        let sub = bin(BinOp::Sub, copy_local(n), int(1, Ty::U64));
        fb.assign(down, less, sub);
        fb.push(
            down,
            Stmt::Assign(word(block), Rvalue::Use(copy_local(less))),
        );
        fb.goto(down, out);
        let b = fb.call(last, Callee::Extern(depth), vec![], Some(d));
        fb.assign(b, deep, bin(BinOp::Ge, copy_local(d), int(128, Ty::U64)));
        let (queues, runs) = (fb.block(), fb.block());
        fb.branch(b, deep, queues, runs);
        fb.assign(queues, value, Rvalue::Cast(copy_local(e), Ty::U64));
        let own = Operand::Const(Const::Func(id), Ty::Ptr);
        fb.assign(queues, glue, Rvalue::Cast(own, Ty::U64));
        let args = vec![copy_local(value), copy_local(glue)];
        let b = fb.call(queues, Callee::Func(queue), args, None);
        fb.goto(b, out);
        let args = vec![copy_place(part(e, env, 3))];
        let b = fb.call(runs, Callee::Extern(dropped), args, None);
        fb.assign(b, back, back_by(e));
        let args = vec![copy_local(back), size(), int(8, Ty::U64)];
        let b = fb.call(b, Callee::Extern(free), args, None);
        fb.goto(b, out);
        fb.ret(out, unit());
        pb.set(id, fb.finish());
        id
    };
    let drop = drop_fn("_Genv_drop_it");
    let other_drop = drop_fn("_Genv_drop_other");

    // `(env) => captured + 1`
    let mut fb = FuncBuilder::internal("code", &[Ty::Ptr], Ty::I64);
    let (e, r, block, n) = (
        fb.param(0),
        fb.local(Ty::I64),
        fb.local(Ty::Ptr),
        fb.local(Ty::U64),
    );
    let mut b = fb.block();
    if with == With::KeptByCode {
        b = fb.call(b, Callee::Extern(keep), vec![copy_local(e)], None);
    }
    if with == With::CountedByCode {
        fb.assign(
            b,
            block,
            bin(BinOp::PtrAdd, copy_local(e), int(-8, Ty::I64)),
        );
        for op in [BinOp::Add, BinOp::Sub] {
            fb.assign(b, n, bin(op, copy_place(word(block)), int(1, Ty::U64)));
            fb.push(b, Stmt::Assign(word(block), Rvalue::Use(copy_local(n))));
        }
    }
    let captured = copy_place(part(e, env, 3));
    fb.assign(b, r, bin(BinOp::Add, captured, int(1, Ty::I64)));
    fb.ret(b, copy_local(r));
    let code = pb.add(fb.finish());

    let mut fb = FuncBuilder::export("main", &[Ty::I64, Ty::Ptr], Ty::I64);
    let (rounds, cell) = (fb.param(0), fb.param(1));
    let (i, sum, r) = (fb.local(Ty::I64), fb.local(Ty::I64), fb.local(Ty::I64));
    let (more, some) = (fb.local(Ty::Bool), fb.local(Ty::Bool));
    let (p, e, d) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let (before, n) = (fb.local(Ty::Ptr), fb.local(Ty::U64));
    let entry = fb.block();
    let (head, body, out) = (fb.block(), fb.block(), fb.block());
    for l in [i, sum] {
        fb.assign(entry, l, Rvalue::Use(int(0, Ty::I64)));
    }
    for l in [before, e] {
        fb.assign(entry, l, Rvalue::Use(int(0, Ty::Ptr)));
    }
    fb.goto(entry, head);
    fb.assign(
        head,
        more,
        bin(BinOp::Lt, copy_local(i), copy_local(rounds)),
    );
    fb.branch(head, more, body, out);
    fb.ret(out, copy_local(sum));
    let args = vec![size(), int(8, Ty::U64)];
    let mut b = fb.call(body, Callee::Extern(alloc), args, Some(p));
    fb.push(b, Stmt::Assign(word(p), Rvalue::Use(int(1, Ty::U64))));
    fb.assign(b, e, bin(BinOp::PtrAdd, copy_local(p), int(8, Ty::I64)));
    let func = |f| Rvalue::Use(Operand::Const(Const::Func(f), Ty::Ptr));
    fb.push(b, Stmt::Assign(part(e, env, 0), func(drop)));
    fb.push(b, Stmt::Assign(part(e, env, 3), Rvalue::Use(copy_local(i))));
    let add = |fb: &mut FuncBuilder, b, by: Operand| {
        fb.assign(b, sum, bin(BinOp::Add, copy_local(sum), by));
    };
    match with {
        With::CountedTwice => {
            let up = bin(BinOp::Add, copy_place(word(p)), int(1, Ty::U64));
            fb.assign(b, n, up);
            fb.push(b, Stmt::Assign(word(p), Rvalue::Use(copy_local(n))));
        }
        With::ReadAfterNext => {
            let (reads, on) = (fb.block(), fb.block());
            fb.assign(b, some, bin(BinOp::Ne, copy_local(before), int(0, Ty::Ptr)));
            fb.branch(b, some, reads, on);
            add(&mut fb, reads, copy_place(part(before, env, 3)));
            fb.goto(reads, on);
            b = on;
        }
        With::Kept => b = fb.call(b, Callee::Extern(keep), vec![copy_local(e)], None),
        With::Stored => fb.push(
            b,
            Stmt::Assign(deref(cell, Ty::Ptr), Rvalue::Use(copy_local(e))),
        ),
        With::OneOfTwo => {
            let (takes, on) = (fb.block(), fb.block());
            fb.assign(b, some, bin(BinOp::Eq, copy_local(i), int(7, Ty::I64)));
            fb.branch(b, some, takes, on);
            let other = Rvalue::Use(copy_place(deref(cell, Ty::Ptr)));
            fb.assign(takes, e, other);
            fb.goto(takes, on);
            b = on;
        }
        With::DropReplaced => fb.push(b, Stmt::Assign(part(e, env, 0), func(other_drop))),
        With::Nothing | With::CountedByCode | With::KeptByCode | With::Large => {}
    }
    let mut b = fb.call(b, Callee::Func(code), vec![copy_local(e)], Some(r));
    add(&mut fb, b, copy_local(r));
    for _ in 0..if with == With::CountedTwice { 2 } else { 1 } {
        fb.assign(b, d, Rvalue::Use(copy_place(part(e, env, 0))));
        fb.assign(b, some, bin(BinOp::Ne, copy_local(d), int(0, Ty::Ptr)));
        let (drops, on) = (fb.block(), fb.block());
        fb.branch(b, some, drops, on);
        let callee = Callee::ptr(copy_local(d), vec![Ty::Ptr], Ty::Unit);
        let after = fb.call(drops, callee, vec![copy_local(e)], None);
        fb.goto(after, on);
        b = on;
    }
    if with == With::ReadAfterNext {
        fb.assign(b, before, Rvalue::Use(copy_local(e)));
    }
    fb.assign(b, i, bin(BinOp::Add, copy_local(i), int(1, Ty::I64)));
    fb.goto(b, head);
    pb.add(fb.finish());
    pb.finish()
}

/// What `main` gives, its allocations, what it leaks, and what it said.
fn run_main(p: &Program, depth: u64) -> (u64, u64, i64, Vec<String>) {
    let host = Heap {
        depth,
        ..Heap::default()
    };
    let mut interp = Interp::new(p, host);
    let cell = interp.mem.alloc_heap(8, 8).expect("a cell");
    let r = interp.call_symbol("main", &[3, cell]).expect("it runs");
    let h = interp.host;
    (r, h.allocs, h.live, h.said)
}

/// Runs the pass over the program `with`; whether its environments moved into the frame.
fn moved(with: With) -> bool {
    let mut p = program(with);
    assert_valid(&p);
    let before = run_main(&p, 0);
    assert_eq!((before.1, before.2), (3, 0), "{with:?}");
    let moved = run(&mut p, Served::default());
    assert_valid(&p);
    let after = run_main(&p, 0);
    assert_eq!((after.0, after.2), (before.0, 0), "{with:?}");
    assert_eq!(after.3, before.3, "{with:?}");
    assert_eq!(after.1, if moved { 0 } else { 3 }, "{with:?}");
    moved
}

#[test]
fn an_environment_only_called_and_dropped_moves() {
    for with in [With::Nothing, With::CountedTwice, With::CountedByCode] {
        assert!(moved(with), "{with:?}");
    }
}

#[test]
fn one_that_something_may_hold_later_stays_on_the_heap() {
    for with in [
        With::ReadAfterNext,
        With::Kept,
        With::KeptByCode,
        With::Stored,
        With::OneOfTwo,
        With::DropReplaced,
        With::Large,
    ] {
        assert!(!moved(with), "{with:?}");
    }
}

/// Where drops nest deep one on the heap is queued. One in a frame is dropped there and then.
#[test]
fn one_in_a_frame_is_never_queued() {
    let mut p = program(With::Nothing);
    let said = run_main(&p, 200).3;
    assert_eq!(said, ["queued[0]"; 3]);
    assert!(run(&mut p, Served::default()));
    let (sum, allocs, live, said) = run_main(&p, 200);
    assert_eq!((sum, allocs, live), (6, 0, 0));
    assert_eq!(said, ["dropped[0]", "dropped[1]", "dropped[2]"]);
}
