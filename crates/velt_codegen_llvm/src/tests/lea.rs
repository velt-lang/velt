//! `lea d(a,b)` stays one instruction for the x86-64 CPU levels (`Target::tuning_args`).

use super::*;
use crate::clang::{compile_args, run_piped};
use crate::target::normalize;

const LINUX: &str = "x86_64-unknown-linux-gnu";

/// `f(x, y) = x + y + 7`.
fn additions() -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("f", &[I64, I64], I64);
    let b = fb.block();
    let (sum, more) = (fb.local(I64), fb.local(I64));
    fb.assign(
        b,
        sum,
        bin(BinOp::Add, copy_local(Local(0)), copy_local(Local(1))),
    );
    fb.assign(b, more, bin(BinOp::Add, copy_local(sum), int(7, I64)));
    fb.ret(b, copy_local(more));
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn an_addition_of_three_parts_is_one_instruction() {
    let Some(clang) = crate::clang_search::clang() else {
        return;
    };
    let ir = emit_ir(&additions(), LINUX).unwrap();
    for cpu in [None, Some("x86-64-v3"), Some("baseline")] {
        let target = normalize(LINUX).unwrap().with_cpu(cpu).unwrap();
        let args = compile_args(&target, true);
        let mut cmd = clang.command();
        cmd.args(args.iter().filter(|a| *a != "-c"));
        cmd.args(["-S", "-", "-o", "-"]);
        let asm = String::from_utf8(run_piped(cmd, &ir, "clang").unwrap()).unwrap();
        assert!(asm.contains("leaq\t7(%rdi,%rsi), %rax"), "{cpu:?}:\n{asm}");
    }
}

#[test]
fn only_optimized_code_for_a_cpu_level_is_tuned() {
    let tuned = |triple: &str, cpu, optimize| {
        let target = normalize(triple).unwrap().with_cpu(cpu).unwrap();
        compile_args(&target, optimize)
            .iter()
            .any(|a| a == "-slow-3ops-lea")
    };
    for triple in [
        LINUX,
        "x86_64-unknown-linux-musl",
        "x86_64-pc-windows-msvc",
        "x86_64-apple-darwin",
    ] {
        assert!(tuned(triple, None, true), "{triple}");
        assert!(!tuned(triple, None, false), "{triple}");
    }
    assert!(!tuned(LINUX, Some("skylake"), true));
    assert!(!tuned("aarch64-unknown-linux-gnu", None, true));
}
