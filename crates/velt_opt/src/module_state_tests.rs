//! Unit tests for caching module state lookups on hand-built VIR: each program runs in the
//! interpreter before and after the pass, with a host that counts the lookups and stops at a
//! slot that is not initialized yet.

use super::{run, Lookups};
use crate::interp::{Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::Ty::*;
use velt_vir::vir::{
    BinOp, BlockId, Callee, Const, ExternFn, ExternId, Local, Operand, Place, Program, Rvalue,
    StaticId, Stmt, Terminator,
};

/// The module state block: 32 bytes made on the first lookup, `ready` in the word before it; slots
/// below `ready` may be read.
struct Host {
    ready: u64,
    block: Option<u64>,
    lookups: usize,
}

impl crate::interp::Host for Host {
    fn call(&mut self, ext: &ExternFn, args: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        match ext.symbol.as_str() {
            // The runtime's entry, or module_blocks.velt's in its prebuilt object.
            "velt_module_state" | "velt_hook_module_state" => {
                self.lookups += 1;
                if args[1] >= self.ready {
                    return Err(Trap::NoReturn("ReferenceError".into()));
                }
                match self.block {
                    Some(p) => Ok(p),
                    None => {
                        let word = mem.alloc_heap(40, 8)?;
                        mem.write(word, &self.ready.to_le_bytes())?;
                        let p = word + 8;
                        mem.write(p, &[0; 32])?;
                        self.block = Some(p);
                        Ok(p)
                    }
                }
            }
            _ => Ok(0),
        }
    }
}

/// `main(n)`'s result and how many lookups it made, or the trap.
fn run_main(p: &Program, n: u64, ready: u64) -> Result<(u64, usize), Trap> {
    let host = Host {
        ready,
        block: None,
        lookups: 0,
    };
    let mut interp = Interp::new(p, host);
    let r = interp.call_symbol("main", &[n])?;
    Ok((r, interp.host.lookups))
}

struct Env {
    pb: ProgramBuilder,
    state: ExternId,
    desc: StaticId,
}

fn env() -> Env {
    let mut pb = ProgramBuilder::new();
    let state = pb.ext("velt_module_state", &[Ptr, U64], Ptr, false);
    let desc = pb.stat(&[0; 48], 8);
    Env { pb, state, desc }
}

impl Env {
    /// `p = velt_module_state(&desc, slot)`; returns the block after the call.
    fn lookup(&self, fb: &mut FuncBuilder, b: BlockId, slot: i128, p: Local) -> BlockId {
        let args = vec![
            Operand::Const(Const::Static(self.desc), Ptr),
            int(slot, U64),
        ];
        fb.call(b, Callee::Extern(self.state), args, Some(p))
    }

    /// Slot `slot` of the block `p` points to (an `i64` at `8 * slot`).
    fn slot(fb: &mut FuncBuilder, b: BlockId, p: Local, slot: i128) -> Place {
        if slot == 0 {
            return deref(p, I64);
        }
        let q = fb.local(Ptr);
        fb.assign(b, q, bin(BinOp::PtrAdd, copy_local(p), int(8 * slot, I64)));
        deref(q, I64)
    }

    fn program(mut self, fb: FuncBuilder) -> Program {
        self.pb.add(fb.finish());
        self.pb.finish()
    }
}

/// `for (i = 0; i < n; i++) s[slot] += i; return s[slot]`, a lookup per access.
fn loop_program(slot: i128) -> Program {
    let env = env();
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let n = fb.param(0);
    let (i, c, p, v, q, r) = (
        fb.local(I64),
        fb.local(Bool),
        fb.local(Ptr),
        fb.local(I64),
        fb.local(Ptr),
        fb.local(I64),
    );
    let entry = fb.block();
    let (head, body, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, i, Rvalue::Use(int(0, I64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let b = env.lookup(&mut fb, body, slot, p);
    let s = Env::slot(&mut fb, b, p, slot);
    fb.assign(b, v, bin(BinOp::Add, copy_place(s.clone()), copy_local(i)));
    fb.push(b, Stmt::Assign(s, Rvalue::Use(copy_local(v))));
    fb.assign(b, i, bin(BinOp::Add, copy_local(i), int(1, I64)));
    fb.goto(b, head);
    let b = env.lookup(&mut fb, exit, slot, q);
    let s = Env::slot(&mut fb, b, q, slot);
    fb.push(b, Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(s))));
    fb.ret(b, copy_local(r));
    env.program(fb)
}

/// Run the pass on `main`; check that the program stays valid and computes the same.
fn optimized(original: &Program, expect_changed: bool) -> Program {
    let mut p = original.clone();
    let lookups = Lookups::find(&p);
    assert_eq!(run(&lookups, &mut p.funcs[0]), expect_changed, "{p}");
    assert_valid(&p);
    p
}

#[test]
fn a_loop_asks_the_runtime_once() {
    let original = loop_program(1);
    let p = optimized(&original, true);
    for n in [0, 1, 7] {
        let (before, asked_before) = run_main(&original, n, u64::MAX).expect("runs");
        let (after, asked_after) = run_main(&p, n, u64::MAX).expect("runs");
        assert_eq!(before, after, "n = {n}");
        assert_eq!(asked_before, n as usize + 1, "n = {n}");
        assert_eq!(asked_after, 1, "n = {n}\n{p}");
    }
}

#[test]
fn an_uninitialized_slot_still_stops_at_its_first_access() {
    let original = loop_program(2);
    let p = optimized(&original, true);
    for n in [0, 3] {
        assert!(matches!(run_main(&original, n, 2), Err(Trap::NoReturn(_))));
        assert!(matches!(run_main(&p, n, 2), Err(Trap::NoReturn(_))));
    }
}

/// `return s[first] + s[second]`, a lookup each.
fn two_slots(first: i128, second: i128) -> Program {
    let env = env();
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let (p, q, a, r) = (fb.local(Ptr), fb.local(Ptr), fb.local(I64), fb.local(I64));
    let b = fb.block();
    let b = env.lookup(&mut fb, b, first, p);
    let s = Env::slot(&mut fb, b, p, first);
    fb.push(b, Stmt::Assign(Place::local(a), Rvalue::Use(copy_place(s))));
    let b = env.lookup(&mut fb, b, second, q);
    let s = Env::slot(&mut fb, b, q, second);
    fb.assign(b, r, bin(BinOp::Add, copy_local(a), copy_place(s)));
    fb.ret(b, copy_local(r));
    env.program(fb)
}

#[test]
fn a_lower_slot_after_a_higher_one_is_not_asked_again() {
    let original = two_slots(3, 1);
    let p = optimized(&original, true);
    assert_eq!(run_main(&original, 0, u64::MAX).expect("runs").1, 2);
    assert_eq!(run_main(&p, 0, u64::MAX).expect("runs").1, 1, "{p}");
    // The first lookup is of the highest slot, so the second one never needs the count.
    assert!(!p.to_string().contains("ms.covers"), "{p}");
    assert!(optimized(&two_slots(1, 3), true)
        .to_string()
        .contains("ms.covers"));
}

#[test]
fn a_higher_slot_after_a_lower_one_asks_again_only_when_not_initialized() {
    let original = two_slots(1, 3);
    let p = optimized(&original, true);
    assert_eq!(run_main(&p, 0, u64::MAX).expect("runs").1, 1, "{p}");
    assert_eq!(run_main(&p, 0, 4).expect("runs").1, 1, "{p}");
    // Slot 3 is not initialized: the second access still stops.
    assert!(matches!(run_main(&p, 0, 2), Err(Trap::NoReturn(_))));
}

/// `s[0]; s[1]; s[2]`: the second lookup finds the count high enough, or the third one would not
/// either.
#[test]
fn the_count_is_read_once() {
    let env = env();
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let mut b = fb.block();
    for slot in 0..3 {
        let p = fb.local(Ptr);
        b = env.lookup(&mut fb, b, slot, p);
    }
    fb.ret(b, int(0, I64));
    let p = optimized(&env.program(fb), true);
    assert_eq!(run_main(&p, 0, u64::MAX).expect("runs").1, 1, "{p}");
    assert_eq!(p.to_string().matches("ms.covers").count(), 1, "{p}");
    assert!(matches!(run_main(&p, 0, 2), Err(Trap::NoReturn(_))));
}

/// `s[1]; if (n) s[3]`: a call that never gets to slot 3 does nothing for it (#6401).
#[test]
fn the_count_is_read_at_the_higher_slot() {
    let env = env();
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let n = fb.param(0);
    let (p, q, c, r) = (fb.local(Ptr), fb.local(Ptr), fb.local(Bool), fb.local(I64));
    let entry = fb.block();
    let (more, exit) = (fb.block(), fb.block());
    let b = env.lookup(&mut fb, entry, 1, p);
    fb.assign(b, r, Rvalue::Use(int(0, I64)));
    fb.assign(b, c, bin(BinOp::Ne, copy_local(n), int(0, I64)));
    fb.branch(b, c, more, exit);
    let b = env.lookup(&mut fb, more, 3, q);
    fb.goto(b, exit);
    fb.ret(exit, copy_local(r));
    let p = optimized(&env.program(fb), true);
    for n in [0, 1] {
        assert_eq!(run_main(&p, n, u64::MAX).expect("runs").1, 1, "{p}");
    }
    let f = &p.funcs[0];
    let asked = f.blocks.iter().find_map(|b| match &b.term {
        Terminator::Call { args, next, .. } if args[1] == int(1, U64) => Some(next.0 as usize),
        _ => None,
    });
    let after = &f.blocks[asked.expect("the first lookup")];
    assert_eq!(after.stmts.len(), 1, "{p}");
    assert!(matches!(after.term, Terminator::Goto(_)), "{p}");
}

#[test]
fn one_lookup_outside_a_loop_is_left_alone() {
    let env = env();
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let (p, r) = (fb.local(Ptr), fb.local(I64));
    let b = fb.block();
    let b = env.lookup(&mut fb, b, 0, p);
    fb.push(
        b,
        Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(deref(p, I64)))),
    );
    fb.ret(b, copy_local(r));
    optimized(&env.program(fb), false);
}

/// The executor's root hook hands the lock to the tasks between two lookups: natively
/// `schedBlockOn`, on a JS host `schedHostMain` (sched_host.velt). Each is a function of the
/// program (its second), which the pass finds by name.
#[test]
fn a_function_that_hands_the_lock_to_the_tasks_is_left_alone() {
    let roots = [
        (velt_common::std_hook!(sched_block_on), vec![U64, U64]),
        (
            velt_common::std_hook!(sched_host_main),
            vec![U64, U64, U64, U64],
        ),
    ];
    for (name, params) in roots {
        let mut env = env();
        let mut fb = FuncBuilder::export("main", &[I64], I64);
        let (p, q, r) = (fb.local(Ptr), fb.local(Ptr), fb.local(I64));
        let b = fb.block();
        let b = env.lookup(&mut fb, b, 0, p);
        let zeros = params.iter().map(|&t| int(0, t)).collect();
        let root = Callee::Func(velt_vir::vir::FuncId(1));
        let b = fb.call(b, root, zeros, None);
        let b = env.lookup(&mut fb, b, 0, q);
        fb.push(
            b,
            Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(deref(q, I64)))),
        );
        fb.ret(b, copy_local(r));
        env.pb.add(fb.finish());
        let mut hf = FuncBuilder::internal(&velt_vir::mangle::mangle(name), &params, Unit);
        let b = hf.block();
        hf.ret(b, Operand::Const(Const::Unit, Unit));
        env.pb.add(hf.finish());
        let program = env.pb.finish();
        let mut p = program.clone();
        assert!(!run(&Lookups::find(&p), &mut p.funcs[0]), "{name}: {p}");
    }
}

/// Whether `main` (function 0) goes on from its call of `callee` by forgetting the lookup it
/// cached (`ms.checked = 0`), so that the next lookup asks again.
fn forgets_after(p: &Program, callee: &Callee) -> bool {
    let f = &p.funcs[0];
    let forgets = |b: BlockId| match f.blocks[b.0 as usize].stmts.first() {
        Some(Stmt::Assign(to, Rvalue::Use(Operand::Const(Const::ZERO, U64)))) => {
            f.locals[to.local.0 as usize].name() == Some("ms.checked")
        }
        _ => false,
    };
    f.blocks.iter().any(|b| match &b.term {
        Terminator::Call {
            callee: c, next, ..
        } => c == callee && forgets(*next),
        _ => false,
    })
}

/// `main` looks a slot up, calls `helper`, and looks it up again; `helper` calls the foreign
/// loop's `letGo` (sched_foreign_loop.velt, `beforeC`'s hand-over before each C call of the
/// loop's code), which may hand the lock over: it may be gone after the call, so the second
/// lookup asks again (#4942). Without the call, or without a foreign loop in the program, the
/// second lookup is the first one's.
#[test]
fn a_lookup_after_a_call_that_may_hand_the_lock_over_asks_again() {
    let mut env = env();
    let main = env.pb.reserve();
    let unit = || Operand::Const(Const::Unit, Unit);
    let name = velt_vir::mangle::mangle(velt_common::std_item!(
        lang_hooks_sched_foreign_loop,
        "letGo"
    ));
    let mut hb = FuncBuilder::internal(&name, &[], Unit);
    let b = hb.block();
    hb.ret(b, unit());
    let let_go = env.pb.add(hb.finish());
    let mut cb = FuncBuilder::internal("helper", &[], Unit);
    let b = cb.block();
    let b = cb.call(b, Callee::Func(let_go), vec![], None);
    cb.ret(b, unit());
    let helper = env.pb.add(cb.finish());
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let (p, q, r) = (fb.local(Ptr), fb.local(Ptr), fb.local(I64));
    let b = fb.block();
    let b = env.lookup(&mut fb, b, 0, p);
    let b = fb.call(b, Callee::Func(helper), vec![], None);
    let b = env.lookup(&mut fb, b, 0, q);
    fb.push(
        b,
        Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(deref(q, I64)))),
    );
    fb.ret(b, copy_local(r));
    env.pb.set(main, fb.finish());
    let program = env.pb.finish();
    let call = Callee::Func(helper);
    assert!(forgets_after(&optimized(&program, true), &call));
    // No foreign loop: the function `helper` calls is another one.
    let mut other = program.clone();
    other.funcs[let_go.0 as usize].symbol = "other".into();
    assert!(!forgets_after(&optimized(&other, true), &call));
    // No call of `letGo` in `helper`.
    let mut program = program;
    let helper_body = &mut program.funcs[helper.0 as usize];
    helper_body.blocks[0].term = Terminator::Return(unit());
    assert!(!forgets_after(&optimized(&program, true), &call));
}

/// In a program with a foreign loop, an indirect call may reach its `runReady()`: a lookup after
/// one asks again. Without a foreign loop it is the one before (#4942).
#[test]
fn a_lookup_after_an_indirect_call_in_a_program_with_a_foreign_loop_asks_again() {
    let mut env = env();
    let main = env.pb.reserve();
    let name = velt_vir::mangle::mangle(velt_common::std_item!(
        lang_hooks_sched_foreign_loop_turn,
        "runReady"
    ));
    let mut hb = FuncBuilder::internal(&name, &[], I64);
    let b = hb.block();
    hb.ret(b, Operand::Const(Const::int(0), I64));
    let run_ready = env.pb.add(hb.finish());
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let (p, q, r) = (fb.local(Ptr), fb.local(Ptr), fb.local(I64));
    let b = fb.block();
    let b = env.lookup(&mut fb, b, 0, p);
    let target = Operand::Const(Const::int(0), Ptr);
    let callee = Callee::ptr(target, vec![], Unit);
    let b = fb.call(b, callee.clone(), vec![], None);
    let b = env.lookup(&mut fb, b, 0, q);
    fb.push(
        b,
        Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(deref(q, I64)))),
    );
    fb.ret(b, copy_local(r));
    env.pb.set(main, fb.finish());
    let program = env.pb.finish();
    assert!(forgets_after(&optimized(&program, true), &callee));
    let mut other = program;
    other.funcs[run_ready.0 as usize].symbol = "other".into();
    assert!(!forgets_after(&optimized(&other, true), &callee));
}

/// `for (i = 0; i < n; i++) s[slot] += i; return s[slot]` on a native target: each access calls
/// std's hook (module_blocks.velt `moduleState`, #2196 9c) with the descriptor cast to an integer,
/// as lowering's `desc_arg` passes it, and casts the block it returns back. The hook asks the
/// host's `velt_module_state` (counted), so fewer hook calls show as fewer lookups. `main` is
/// the program's first function, as `optimized` expects.
fn hooked_loop_program(slot: i128) -> Program {
    looked_up_loop_program(slot, None)
}

/// The same with the lookup a call of `entry` when given: the hook as an entry point of its
/// module's prebuilt object (`velt_hook_module_state`), an extern with the hook's signature.
fn looked_up_loop_program(slot: i128, entry: Option<&str>) -> Program {
    let mut env = env();
    let lookup = match entry {
        Some(symbol) => Callee::Extern(env.pb.ext(symbol, &[U64, U64], U64, false)),
        None => Callee::Func(velt_vir::vir::FuncId(1)),
    };
    let hook = velt_vir::mangle::mangle(velt_common::std_hook!(module_state));
    let main_id = velt_vir::vir::FuncId(0);
    let hook_id = velt_vir::vir::FuncId(1);
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let n = fb.param(0);
    let (i, c, v, r) = (fb.local(I64), fb.local(Bool), fb.local(I64), fb.local(I64));
    let entry = fb.block();
    let (head, body, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, i, Rvalue::Use(int(0, I64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let desc = env.desc;
    let access = |fb: &mut FuncBuilder, b: BlockId| -> (BlockId, Local) {
        let (t, u, p) = (fb.local(U64), fb.local(U64), fb.local(Ptr));
        let s = Operand::Const(Const::Static(desc), Ptr);
        fb.assign(b, t, Rvalue::Cast(s, U64));
        let args = vec![copy_local(t), int(slot, U64)];
        let b = fb.call(b, lookup.clone(), args, Some(u));
        fb.assign(b, p, Rvalue::Cast(copy_local(u), Ptr));
        (b, p)
    };
    let (b, p) = access(&mut fb, body);
    let s = Env::slot(&mut fb, b, p, slot);
    fb.assign(b, v, bin(BinOp::Add, copy_place(s.clone()), copy_local(i)));
    fb.push(b, Stmt::Assign(s, Rvalue::Use(copy_local(v))));
    fb.assign(b, i, bin(BinOp::Add, copy_local(i), int(1, I64)));
    fb.goto(b, head);
    let (b, q) = access(&mut fb, exit);
    let s = Env::slot(&mut fb, b, q, slot);
    fb.push(b, Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(s))));
    fb.ret(b, copy_local(r));
    assert_eq!(env.pb.add(fb.finish()), main_id);
    // The hook: `(desc: u64, slot: u64) -> u64`, the runtime's lookup through casts.
    let mut hf = FuncBuilder::internal(&hook, &[U64, U64], U64);
    let (q, rp, rr) = (hf.local(Ptr), hf.local(Ptr), hf.local(U64));
    let b = hf.block();
    hf.assign(b, q, Rvalue::Cast(copy_local(hf.param(0)), Ptr));
    let args = vec![copy_local(q), copy_local(hf.param(1))];
    let b = hf.call(b, Callee::Extern(env.state), args, Some(rp));
    hf.assign(b, rr, Rvalue::Cast(copy_local(rp), U64));
    hf.ret(b, copy_local(rr));
    assert_eq!(env.pb.add(hf.finish()), hook_id);
    env.pb.finish()
}

/// A program that calls module_blocks.velt's prebuilt object asks its entry point once too: the
/// extern `velt_hook_module_state`, with the descriptor cast to an integer as the hook takes it.
#[test]
fn a_loop_calls_the_prebuilt_entry_point_once() {
    let symbol = velt_common::std_hooks::prebuilt::symbol(
        &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::module_state],
    );
    assert_eq!(symbol, "velt_hook_module_state");
    let original = looked_up_loop_program(1, Some(&symbol));
    let p = optimized(&original, true);
    for n in [0, 1, 7] {
        let (before, asked_before) = run_main(&original, n, u64::MAX).expect("runs");
        let (after, asked_after) = run_main(&p, n, u64::MAX).expect("runs");
        assert_eq!(before, after, "n = {n}");
        assert_eq!(asked_before, n as usize + 1, "n = {n}");
        assert_eq!(asked_after, 1, "n = {n}\n{p}");
    }
}

#[test]
fn a_loop_calls_std_s_hook_once() {
    let original = hooked_loop_program(1);
    let p = optimized(&original, true);
    for n in [0, 1, 7] {
        let (before, asked_before) = run_main(&original, n, u64::MAX).expect("runs");
        let (after, asked_after) = run_main(&p, n, u64::MAX).expect("runs");
        assert_eq!(before, after, "n = {n}");
        assert_eq!(asked_before, n as usize + 1, "n = {n}");
        assert_eq!(asked_after, 1, "n = {n}\n{p}");
    }
}

/// The loop of [`loop_program`] reaching the block through lowering's lookup function
/// (`_Gmodule_state(slot) -> ptr`, which calls the runtime's entry with the descriptor), as library
/// code does, where the inliner leaves the call so that the descriptor stays out of it.
fn state_func_loop_program(slot: i128) -> Program {
    lookup_loop_program(super::MODULE_STATE, (slot, slot))
}

/// The same through the lookup function `name`: slot `slots.0` in the loop, `slots.1` after it.
fn lookup_loop_program(name: &str, slots: (i128, i128)) -> Program {
    let mut env = env();
    let main_id = velt_vir::vir::FuncId(0);
    let state_id = velt_vir::vir::FuncId(1);
    let mut fb = FuncBuilder::export("main", &[I64], I64);
    let n = fb.param(0);
    let (i, c, p, v, q, r) = (
        fb.local(I64),
        fb.local(Bool),
        fb.local(Ptr),
        fb.local(I64),
        fb.local(Ptr),
        fb.local(I64),
    );
    let entry = fb.block();
    let (head, body, exit) = (fb.block(), fb.block(), fb.block());
    fb.assign(entry, i, Rvalue::Use(int(0, I64)));
    fb.goto(entry, head);
    fb.assign(head, c, bin(BinOp::Lt, copy_local(i), copy_local(n)));
    fb.branch(head, c, body, exit);
    let call = |fb: &mut FuncBuilder, b: BlockId, slot: i128, p: Local| {
        fb.call(b, Callee::Func(state_id), vec![int(slot, U64)], Some(p))
    };
    let b = call(&mut fb, body, slots.0, p);
    let s = Env::slot(&mut fb, b, p, slots.0);
    fb.assign(b, v, bin(BinOp::Add, copy_place(s.clone()), copy_local(i)));
    fb.push(b, Stmt::Assign(s, Rvalue::Use(copy_local(v))));
    fb.assign(b, i, bin(BinOp::Add, copy_local(i), int(1, I64)));
    fb.goto(b, head);
    let b = call(&mut fb, exit, slots.1, q);
    let s = Env::slot(&mut fb, b, q, slots.1);
    fb.push(b, Stmt::Assign(Place::local(r), Rvalue::Use(copy_place(s))));
    fb.ret(b, copy_local(r));
    assert_eq!(env.pb.add(fb.finish()), main_id);
    let mut sf = FuncBuilder::internal(name, &[U64], Ptr);
    let rp = sf.local(Ptr);
    let b = sf.block();
    let args = vec![
        Operand::Const(Const::Static(env.desc), Ptr),
        copy_local(sf.param(0)),
    ];
    let b = sf.call(b, Callee::Extern(env.state), args, Some(rp));
    sf.ret(b, copy_local(rp));
    assert_eq!(env.pb.add(sf.finish()), state_id);
    env.pb.finish()
}

#[test]
fn a_loop_calls_the_lookup_function_once() {
    let original = state_func_loop_program(1);
    let p = optimized(&original, true);
    for n in [0, 1, 7] {
        let (before, asked_before) = run_main(&original, n, u64::MAX).expect("runs");
        let (after, asked_after) = run_main(&p, n, u64::MAX).expect("runs");
        assert_eq!(before, after, "n = {n}");
        assert_eq!(asked_before, n as usize + 1, "n = {n}");
        assert_eq!(asked_after, 1, "n = {n}\n{p}");
    }
    // An uninitialized slot still stops at its first access.
    let original = state_func_loop_program(2);
    let p = optimized(&original, true);
    assert!(matches!(run_main(&p, 3, 2), Err(Trap::NoReturn(_))));
}

/// The lookup that takes no lock is asked once for each slot: how many are initialized may only be read
/// with acquire order there, which the word before the block is not.
#[test]
fn a_loop_calls_the_lookup_without_the_lock_once_for_each_slot() {
    for (slots, asks) in [((1, 1), 1), ((0, 1), 2)] {
        let original = lookup_loop_program(super::MODULE_FIXED, slots);
        let p = optimized(&original, true);
        for n in [1, 7] {
            let (before, _) = run_main(&original, n, u64::MAX).expect("runs");
            let (after, asked) = run_main(&p, n, u64::MAX).expect("runs");
            assert_eq!(before, after, "n = {n}");
            assert_eq!(asked, asks, "{slots:?}, n = {n}\n{p}");
        }
    }
    // With the lock the word before the block says so for the higher one, or it is asked for too.
    let original = lookup_loop_program(super::MODULE_STATE, (0, 1));
    let p = optimized(&original, true);
    let (_, asked) = run_main(&p, 7, u64::MAX).expect("runs");
    assert_eq!(asked, 1, "{p}");
}
