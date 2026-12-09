//! Which locals are frozen where a loop exits (`loop_exits`), on hand-built VIR: a function of
//! counting loops one after another, each summing its counter, the sums added up after them.

use super::*;
use crate::tests::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

/// What the loops of [`counting`] hold besides the counter and the sum.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    Nothing,
    /// The first loop also assigns a local whose address is taken.
    Taken,
    /// The first loop also assigns a float.
    Float,
    /// The first loop's body ends in a call that may unwind to a cleanup pad outside the loop
    /// (the last block of the exits [`counting`] returns).
    Unwind,
    /// The first loop's body is an inner loop summing its own counter (`other`) into the sum;
    /// the inner loop's exit, inside the outer loop, is the last block of the exits.
    Nested,
    /// The first loop computes `other = i + 1` in each iteration and leaves for a failure block
    /// that reads it, outside the loops (the last block of the exits), when it is not below `n`.
    Temporary,
    /// Each sum goes to a call after its loop instead of the total.
    Reported,
    /// The first exit assigns the sum again before it adds it to the total.
    Rewritten,
    /// A block nothing reaches assigns `other` and goes into the first loop's body.
    Unreached,
    /// Each sum is copied to `other` after its loop, which is added to the total (an inlined
    /// call's result goes to the call's destination first).
    Copied,
}

/// `f(n)`: `loops` times `s = 0; for (i = 0; i < n; i++) s += i; t += s;`, then `return t`.
/// Returns the function, the exit block of each loop and the locals `(i, s, other)`.
fn counting(loops: usize, extra: Extra) -> (Function, Vec<BlockId>, [u32; 3]) {
    let mut fb = FuncBuilder::internal("f", &[I64], I64);
    let n = fb.param(0);
    let (i, s, c, t) = (fb.local(I64), fb.local(I64), fb.local(Bool), fb.local(I64));
    let (other, q) = match extra {
        Extra::Float => (fb.local(F64), fb.local(Ptr)),
        _ => (fb.local(I64), fb.local(Ptr)),
    };
    let mut at = fb.block();
    fb.assign(at, t, Rvalue::Use(int(0, I64)));
    if extra == Extra::Taken {
        fb.assign(at, q, Rvalue::AddrOf(Place::local(other)));
    }
    let mut exits = Vec::new();
    let mut pads = Vec::new();
    for k in 0..loops {
        let (head, mut body, exit) = (fb.block(), fb.block(), fb.block());
        fb.assign(at, s, Rvalue::Use(int(0, I64)));
        fb.assign(at, i, Rvalue::Use(int(0, I64)));
        fb.goto(at, head);
        fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
        fb.branch(head, c, body, exit);
        if k == 0 && extra == Extra::Nested {
            let (ihead, ibody, iexit) = (fb.block(), fb.block(), fb.block());
            fb.assign(body, other, Rvalue::Use(int(0, I64)));
            fb.goto(body, ihead);
            fb.assign(ihead, c, bin(BinOp::Lt, copy_local(other), copy_local(n)));
            fb.branch(ihead, c, ibody, iexit);
            fb.assign(ibody, s, bin(BinOp::Add, copy_local(s), copy_local(other)));
            fb.assign(
                ibody,
                other,
                bin(BinOp::Add, copy_local(other), int(1, I64)),
            );
            fb.goto(ibody, ihead);
            pads.push(iexit);
            body = iexit;
        }
        if k == 0 && extra == Extra::Temporary {
            let (fail, next) = (fb.block(), fb.block());
            fb.assign(body, other, bin(BinOp::Add, copy_local(i), int(1, I64)));
            fb.assign(body, c, bin(BinOp::Lt, copy_local(other), copy_local(n)));
            fb.branch(body, c, next, fail);
            fb.assign(fail, t, bin(BinOp::Add, copy_local(t), copy_local(other)));
            fb.ret(fail, copy_local(t));
            pads.push(fail);
            body = next;
        }
        if k == 0 && extra == Extra::Unreached {
            let dead = fb.block();
            fb.assign(dead, other, Rvalue::Use(int(1, I64)));
            fb.goto(dead, body);
        }
        fb.assign(body, s, bin(BinOp::Add, copy_local(s), copy_local(i)));
        if k == 0 && matches!(extra, Extra::Taken | Extra::Float) {
            let one = match extra {
                Extra::Float => float(1.0, F64),
                _ => int(1, I64),
            };
            fb.assign(body, other, Rvalue::Use(one));
        }
        fb.assign(body, i, bin(BinOp::Add, copy_local(i), int(1, I64)));
        if k == 0 && extra == Extra::Unwind {
            // The pad reads the sum, so only the unwind edge keeps it from freezing it.
            let pad = fb.block();
            fb.assign(pad, other, Rvalue::Use(copy_local(s)));
            fb.term(pad, Terminator::Unreachable);
            let call = Terminator::Call {
                callee: Callee::Extern(ExternId(0)),
                args: Vec::new(),
                dest: None,
                next: head,
                unwind: Some(pad),
            };
            fb.term(body, call);
            pads.push(pad);
        } else {
            fb.goto(body, head);
        }
        exits.push(exit);
        at = exit;
        if k == 0 && extra == Extra::Rewritten {
            fb.assign(at, s, Rvalue::Use(int(5, I64)));
        }
        if extra == Extra::Reported {
            let next = fb.block();
            let report = Terminator::Call {
                callee: Callee::Extern(ExternId(0)),
                args: vec![copy_local(s)],
                dest: None,
                next,
                unwind: None,
            };
            fb.term(at, report);
            at = next;
        } else if extra == Extra::Copied {
            fb.assign(at, other, Rvalue::Use(copy_local(s)));
            fb.assign(at, t, bin(BinOp::Add, copy_local(t), copy_local(other)));
        } else {
            fb.assign(at, t, bin(BinOp::Add, copy_local(t), copy_local(s)));
        }
    }
    // What the first loop also assigned is read after the loops, so it is live at their exits.
    match extra {
        Extra::Taken | Extra::Unreached => {
            fb.assign(at, t, bin(BinOp::Add, copy_local(t), copy_local(other)))
        }
        Extra::Float => {
            fb.assign(at, s, Rvalue::Cast(copy_local(other), I64));
            fb.assign(at, t, bin(BinOp::Add, copy_local(t), copy_local(s)));
        }
        _ => {}
    }
    fb.ret(at, copy_local(t));
    exits.extend(pads);
    (fb.finish(), exits, [i.0, s.0, other.0])
}

#[test]
fn each_loop_freezes_what_it_assigns_where_it_exits() {
    let (f, exits, [i, s, _]) = counting(MIN_LOOPS, Extra::Nothing);
    let frozen = frozen(&f).at;
    for &e in &exits {
        // The comparison's `Bool` is no integer, and the counter is set again before the next
        // loop reads it: only the sum.
        assert_eq!(frozen[e.0 as usize], vec![s], "counter {i}");
    }
    let elsewhere = (0..f.blocks.len()).filter(|b| !exits.iter().any(|e| e.0 as usize == *b));
    for b in elsewhere {
        assert!(frozen[b].is_empty(), "block {b}: {:?}", frozen[b]);
    }
}

/// The locals frozen at each exit [`counting`] returns.
fn at_exits(loops: usize, extra: Extra) -> (Vec<Vec<u32>>, [u32; 3]) {
    let (f, exits, locals) = counting(loops, extra);
    let frozen = frozen(&f).at;
    (
        exits.iter().map(|e| frozen[e.0 as usize].clone()).collect(),
        locals,
    )
}

#[test]
fn an_inner_loops_exit_inside_the_outer_loop_is_left() {
    let (at, [_, s, _]) = at_exits(MIN_LOOPS, Extra::Nested);
    // The outer loop's exit freezes the sum, the inner loop's exit nothing.
    assert_eq!(at[0], vec![s]);
    assert_eq!(at[MIN_LOOPS], Vec::<u32>::new());
}

#[test]
fn a_temporary_of_one_iteration_is_left() {
    // The failure block reads `other` in an addition, but the loop does not carry it.
    let (at, [_, s, other]) = at_exits(MIN_LOOPS, Extra::Temporary);
    assert_eq!(at[MIN_LOOPS], Vec::<u32>::new(), "other {other}");
    assert_eq!(at[0], vec![s]);
}

#[test]
fn a_sum_that_only_goes_to_a_call_is_left() {
    let (at, _) = at_exits(MIN_LOOPS, Extra::Reported);
    assert!(at.iter().all(Vec::is_empty), "{at:?}");
}

#[test]
fn a_sum_copied_into_the_addition_is_frozen() {
    let (at, [_, s, other]) = at_exits(MIN_LOOPS, Extra::Copied);
    for frozen in &at {
        assert_eq!(frozen, &vec![s], "other {other}");
    }
}

#[test]
fn a_sum_assigned_again_at_the_exit_is_left() {
    let (at, [_, s, _]) = at_exits(MIN_LOOPS, Extra::Rewritten);
    assert_eq!(at[0], Vec::<u32>::new());
    assert_eq!(at[1], vec![s]);
}

#[test]
fn an_unreached_block_joins_no_loop() {
    // `other` is read after the loops, but only the unreached block assigns it.
    let (at, [_, s, other]) = at_exits(MIN_LOOPS, Extra::Unreached);
    assert_eq!(at[0], vec![s], "other {other}");
}

#[test]
fn fewer_loops_freeze_only_the_return() {
    let (f, _, _) = counting(MIN_LOOPS - 1, Extra::Nothing);
    let frozen = frozen(&f);
    assert!(frozen.at.iter().all(Vec::is_empty));
    assert!(frozen.ret);
}

#[test]
fn without_a_loop_nothing_is_frozen() {
    let (f, _, _) = counting(0, Extra::Nothing);
    assert_eq!(
        frozen(&f),
        Frozen {
            at: vec![Vec::new(); f.blocks.len()],
            ret: false
        }
    );
}

/// The IR of `f` from [`counting`] with `loops` loops.
fn ir_of(loops: usize) -> (String, Vec<BlockId>, u32) {
    let (f, exits, [_, s, _]) = counting(loops, Extra::Nothing);
    let mut pb = ProgramBuilder::new();
    pb.add(f);
    let mut main = FuncBuilder::export("velt_main", &[], I32);
    let b = main.block();
    main.ret(b, int(0, I32));
    pb.add(main.finish());
    let ir = crate::emit_ir(&pb.finish(), "aarch64-unknown-linux-gnu").expect("emit_ir");
    let start = ir.find("@\"f\"(").expect("f");
    let f = ir[start..start + ir[start..].find("\n}\n").expect("end of f")].to_string();
    (f, exits, s)
}

#[test]
fn a_function_with_a_loop_returns_a_frozen_value() {
    let (f, _, _) = ir_of(1);
    let lines: Vec<&str> = f.lines().map(str::trim).collect();
    let ret = lines
        .iter()
        .position(|l| l.starts_with("ret i64 "))
        .expect("ret");
    let returned = lines[ret].trim_start_matches("ret i64 ");
    assert!(
        lines[ret - 1].starts_with(&format!("{returned} = freeze i64 ")),
        "{f}"
    );
    let (f, _, _) = ir_of(0);
    assert!(!f.contains("freeze"), "{f}");
}

#[test]
fn a_taken_local_or_a_float_is_left() {
    for extra in [Extra::Taken, Extra::Float] {
        let (f, exits, [i, s, other]) = counting(MIN_LOOPS, extra);
        let first = &frozen(&f).at[exits[0].0 as usize];
        assert_eq!(first, &vec![s], "counter {i}, other {other}");
    }
    // The same local, its address not taken, is frozen.
    let (mut f, exits, [i, s, other]) = counting(MIN_LOOPS, Extra::Taken);
    for b in &mut f.blocks {
        b.stmts
            .retain(|st| !matches!(st, Stmt::Assign(_, Rvalue::AddrOf(_))));
    }
    assert_eq!(
        frozen(&f).at[exits[0].0 as usize],
        vec![s, other],
        "counter {i}"
    );
}

#[test]
fn a_cleanup_pad_freezes_nothing() {
    let (f, exits, [i, s, _]) = counting(MIN_LOOPS, Extra::Unwind);
    let frozen = frozen(&f).at;
    let pad = exits[MIN_LOOPS].0 as usize;
    assert!(frozen[pad].is_empty(), "{:?}", frozen[pad]);
    assert_eq!(frozen[exits[0].0 as usize], vec![s], "counter {i}");
}

#[test]
fn the_ir_freezes_the_slot_at_the_exit() {
    let (f, exits, s) = ir_of(MIN_LOOPS);
    // The sum at each exit, and the return.
    assert_eq!(f.matches(" = freeze i64 ").count(), MIN_LOOPS + 1, "{f}");
    // At the first exit: the sum's slot loaded, frozen and stored back.
    let exit = format!("bb{}:", exits[0].0);
    let after: Vec<&str> = f[f.find(&exit).expect("exit")..]
        .lines()
        .skip(1)
        .take(6)
        .collect();
    let slot = format!("ptr %l{s}, align 8");
    let load = after
        .iter()
        .position(|l| l.contains("= load i64, ") && l.ends_with(&slot));
    let load = load.unwrap_or_else(|| panic!("no load of the sum at the exit:\n{f}"));
    assert!(after[load + 1].contains("= freeze i64 "), "{f}");
    assert!(
        after[load + 2].starts_with("  store i64 ") && after[load + 2].ends_with(&slot),
        "{f}"
    );
}
