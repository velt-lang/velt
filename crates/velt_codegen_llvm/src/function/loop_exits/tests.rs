//! Which locals are frozen where a loop exits (`loop_exits`), on hand-built VIR: a function of
//! counting loops one after another, each adding its counter into an accumulator.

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
}

/// `f(n)`: `loops` loops `for (i = 0; i < n; i++) s += i;`, then `return s`. Returns the
/// function, the exit block of each loop and the locals `(i, s, other)`.
fn counting(loops: usize, extra: Extra) -> (Function, Vec<BlockId>, [u32; 3]) {
    let mut fb = FuncBuilder::internal("f", &[I64], I64);
    let n = fb.param(0);
    let (i, s, c) = (fb.local(I64), fb.local(I64), fb.local(Bool));
    let (other, q) = match extra {
        Extra::Float => (fb.local(F64), fb.local(Ptr)),
        _ => (fb.local(I64), fb.local(Ptr)),
    };
    let mut at = fb.block();
    fb.assign(at, s, Rvalue::Use(int(0, I64)));
    if extra == Extra::Taken {
        fb.assign(at, q, Rvalue::AddrOf(Place::local(other)));
    }
    let mut exits = Vec::new();
    let mut pads = Vec::new();
    for k in 0..loops {
        let (head, body, exit) = (fb.block(), fb.block(), fb.block());
        fb.assign(at, i, Rvalue::Use(int(0, I64)));
        fb.goto(at, head);
        fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
        fb.branch(head, c, body, exit);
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
    }
    // What the first loop also assigned is read after the loops, so it is live at their exits.
    match extra {
        Extra::Taken => fb.assign(at, s, bin(BinOp::Add, copy_local(s), copy_local(other))),
        Extra::Float => fb.assign(at, s, Rvalue::Cast(copy_local(other), I64)),
        Extra::Nothing | Extra::Unwind => {}
    }
    fb.ret(at, copy_local(s));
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
