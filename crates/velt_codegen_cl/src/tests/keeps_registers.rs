//! Functions that keep their callers' registers (`vir::Function::keeps_registers`, abi.rs `convention`).

use cranelift_codegen::isa::CallConv;

use super::jit::{call_capturing, run, stub_symbols};
use super::*;
use crate::abi::{func_signature, Reached};
use crate::{DevSession, Reload};

/// `fn f(out: Ptr, x: f64)`: `*out = x + 1 + 2 + …`, each number in a local of its own, so that it
/// uses more float registers than the platform keeps over a call.
fn helper(keeps: bool, first: f64) -> Function {
    let mut fb = FuncBuilder::internal("helper", &[Ty::Ptr, Ty::F64], Ty::Unit);
    let (out, x) = (fb.param(0), fb.param(1));
    let b = fb.block();
    let parts: Vec<Local> = (0..14)
        .map(|n| {
            let l = fb.local(Ty::F64);
            let by = float(first + n as f64, Ty::F64);
            fb.assign(b, l, Rvalue::Binary(BinOp::Mul, copy_local(x), by));
            l
        })
        .collect();
    let sum = fb.local(Ty::F64);
    fb.assign(b, sum, Rvalue::Use(float(0.0, Ty::F64)));
    for l in parts.iter().rev().chain(&parts) {
        fb.assign(
            b,
            sum,
            Rvalue::Binary(BinOp::Add, copy_local(sum), copy_local(*l)),
        );
    }
    let to = place(out, vec![Proj::Deref(Ty::F64)]);
    fb.push(b, Stmt::Assign(to, Rvalue::Use(copy_local(sum))));
    fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
    let mut f = fb.finish();
    f.rare = true;
    f.inline = Inline::Never;
    f.keeps_registers = keeps;
    f
}

/// A loop with five floats and `ints` integers that live over a call of [`helper`], by its name or through a
/// pointer, whose caller knows nothing of the convention. It prints what they come to.
fn program(keeps: bool, by_pointer: bool, (first, ints): (f64, usize)) -> Program {
    let (mut pb, rt) = ProgramBuilder::new();
    let f = pb.add(helper(keeps, first));
    let mut fb = FuncBuilder::internal("loops", &[], Ty::Unit);
    let entry = fb.block();
    let held: Vec<Local> = (0..5).map(|_| fb.local(Ty::F64)).collect();
    let whole: Vec<Local> = (0..ints).map(|_| fb.local(Ty::I64)).collect();
    let (i, more) = (fb.local(Ty::I64), fb.local(Ty::Bool));
    let (out, at) = (fb.local(Ty::F64), fb.local(Ty::Ptr));
    for (n, l) in held.iter().enumerate() {
        fb.assign(entry, *l, Rvalue::Use(float(n as f64 + 0.5, Ty::F64)));
    }
    for (n, l) in whole.iter().enumerate() {
        fb.assign(entry, *l, Rvalue::Use(int(n as i128 + 1, Ty::I64)));
    }
    fb.assign(entry, i, Rvalue::Use(int(0, Ty::I64)));
    let (head, body) = (fb.block(), fb.block());
    fb.term(entry, Terminator::Goto(head));
    fb.assign(
        head,
        more,
        Rvalue::Binary(BinOp::Lt, copy_local(i), int(10, Ty::I64)),
    );
    fb.assign(body, at, Rvalue::AddrOf(Place::local(out)));
    let callee = match by_pointer {
        true => Callee::ptr(
            Operand::Const(Const::Func(f), Ty::Ptr),
            vec![Ty::Ptr, Ty::F64],
            Ty::Unit,
        ),
        false => Callee::Func(f),
    };
    let args = vec![copy_local(at), copy_local(held[0])];
    let next = fb.call(body, callee, args, None);
    for l in &held {
        let more = Rvalue::Binary(BinOp::Add, copy_local(*l), copy_local(out));
        fb.assign(next, *l, more);
        let less = Rvalue::Binary(BinOp::Mul, copy_local(*l), float(0.0078125, Ty::F64));
        fb.assign(next, *l, less);
    }
    // Each takes from the one after it, so all of them live over the next call.
    for (n, l) in whole.iter().enumerate() {
        let from = copy_local(whole[(n + 1) % whole.len()]);
        fb.assign(next, *l, Rvalue::Binary(BinOp::Add, copy_local(*l), from));
    }
    fb.assign(
        next,
        i,
        Rvalue::Binary(BinOp::Add, copy_local(i), int(1, Ty::I64)),
    );
    fb.term(next, Terminator::Goto(head));
    let done = fb.block();
    fb.term(
        head,
        Terminator::Branch {
            cond: copy_local(more),
            then: body,
            els: done,
        },
    );
    // One number of each kind, so that no print has them live over it: over its call the platform keeps
    // few registers, and the allocator would take those in the loop as well.
    let (f, w) = (fb.local(Ty::F64), fb.local(Ty::I64));
    fb.assign(done, f, Rvalue::Use(float(0.0, Ty::F64)));
    fb.assign(done, w, Rvalue::Use(int(0, Ty::I64)));
    for l in &held {
        let times = Rvalue::Binary(BinOp::Mul, copy_local(f), float(3.0, Ty::F64));
        fb.assign(done, f, times);
        fb.assign(
            done,
            f,
            Rvalue::Binary(BinOp::Add, copy_local(f), copy_local(*l)),
        );
    }
    for l in &whole {
        let times = Rvalue::Binary(BinOp::Mul, copy_local(w), int(31, Ty::I64));
        fb.assign(done, w, times);
        fb.assign(
            done,
            w,
            Rvalue::Binary(BinOp::Add, copy_local(w), copy_local(*l)),
        );
    }
    let mut out = Out {
        fb: &mut fb,
        rt: &rt,
        cur: done,
    };
    out.line(copy_local(f), Ty::F64);
    out.line(copy_local(w), Ty::I64);
    let end = out.cur;
    fb.term(
        end,
        Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
    );
    let loops = pb.add(fb.finish());
    // (`velt_main` has run when a dev version is changed: it can't change then.)
    let (mut main, b) = main_fb();
    let end = main.call(b, Callee::Func(loops), vec![], None);
    pb.add(finish_main(main, end, 0));
    pb.p
}

#[test]
fn what_lives_over_a_call_is_what_it_was() {
    for optimize in [false, true] {
        let expected = run(&program(false, false, (1.0, 12)), optimize).unwrap();
        assert_eq!(expected.1.lines().count(), 2, "{}", expected.1);
        for by_pointer in [false, true] {
            let kept = program(true, by_pointer, (1.0, 12));
            velt_vir::verify(&kept).unwrap();
            assert_eq!(run(&kept, optimize).unwrap(), expected, "{by_pointer}");
        }
    }
}

#[test]
fn one_convention_for_the_function_and_its_calls() {
    let program = program(true, false, (1.0, 12));
    for (target, own) in [
        ("x86_64-unknown-linux-gnu", CallConv::PreserveAll),
        ("x86_64-apple-darwin", CallConv::PreserveAll),
        ("x86_64-pc-windows-msvc", CallConv::WindowsFastcall),
        ("aarch64-unknown-linux-gnu", CallConv::SystemV),
        ("aarch64-apple-darwin", CallConv::AppleAarch64),
    ] {
        let isa = crate::isa::make_isa(target, None, true, true).unwrap();
        // Its definition and each call of it by name take this one signature (compile.rs, module.rs,
        // function/target.rs).
        let of = |f: &Function| func_signature(&*isa, Reached::Directly, &program, f).unwrap();
        let dev = |f: &Function| func_signature(&*isa, Reached::ByTrampoline, &program, f).unwrap();
        let mut f = helper(true, 1.0);
        assert_eq!(of(&f).call_conv, own, "{target}");
        assert!(of(&f).returns.is_empty(), "{target}");
        // Without its code, as it is while others are compiled beside it.
        f.blocks.clear();
        assert_eq!(of(&f).call_conv, own, "{target}");
        // A trampoline, or a linker's stub to another object's, uses a register between the two.
        assert_eq!(dev(&f).call_conv, isa.default_call_conv(), "{target}");
        for linkage in [Linkage::Import, Linkage::Export] {
            f.linkage = linkage;
            assert_eq!(of(&f).call_conv, isa.default_call_conv(), "{target}");
        }
        assert_eq!(of(&helper(false, 1.0)).call_conv, isa.default_call_conv());
    }
}

/// A dev version's call goes through a trampoline, which uses a register: before and after a reload that
/// replaces the helper alone. With each number of values, as the allocator chooses who has that one.
#[test]
fn a_dev_version_s_values_live_over_a_call_too() {
    for ints in 1..=24 {
        let of = |first: f64| program(true, false, (first, ints));
        let mut session = DevSession::new(&stub_symbols());
        let loaded = session.load(&of(1.0)).expect("load");
        for (first, swapped) in [(1.0, 0), (2.0, 1)] {
            let outcome = session.reload(&of(first)).expect("reload");
            assert_eq!(outcome, Reload::Swapped { functions: swapped });
            let whole = run(&of(first), false).unwrap();
            assert_eq!(call_capturing(loaded.main()), whole, "{ints} {first}");
        }
    }
}

#[test]
fn one_that_returns_a_value_is_no_program() {
    let mut p = program(true, false, (1.0, 12));
    let f = p.funcs.iter_mut().find(|f| f.keeps_registers).unwrap();
    f.ret = Ty::I64;
    let e = velt_vir::verify(&p).unwrap_err();
    assert!(
        format!("{e:?}").contains("keeps its callers' registers"),
        "{e:?}"
    );
}
