//! The order of optimized x86-64 code (`crate::scheduling`): a block that keeps more floats
//! alive than there are registers is ordered to spill less than in the order it was written.

use super::*;
use crate::clang::{compile_args, run_piped};
use crate::target::{normalize, Target};

const X86: &str = "x86_64-unknown-linux-gnu";
/// Every x86-64 target velt builds for.
const X86_TARGETS: [&str; 4] = [
    X86,
    "x86_64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
    "x86_64-apple-darwin",
];

/// clang's arguments for optimized code, but for the input and output.
fn optimizing(target: &Target) -> Vec<String> {
    let mut args = compile_args(target, true);
    args.extend(crate::scheduling::args(target).map(String::from));
    args
}

/// `q[i] = (p[i] - p[i + 1])² + p[i + 5]` for 20 `i` (modulo 20), one step for every `i` before
/// the next step: written in this order, all 20 values of each step are alive at once.
fn step_by_step() -> Program {
    const N: u32 = 20;
    let mut pb = ProgramBuilder::new();
    let fields: Vec<_> = (0..N).map(|i| (F64, i * 8)).collect();
    let row = pb.agg("Row", N * 8, 8, &fields);
    let mut fb = FuncBuilder::export("f", &[Ptr, Ptr], Unit);
    let b = fb.block();
    let at = |p: u32, i: u32| Place {
        local: Local(p),
        proj: vec![Proj::Deref(Agg(row)), Proj::Field(i % N)],
    };
    let mut step = |value: &dyn Fn(u32) -> Rvalue| -> Vec<Local> {
        (0..N)
            .map(|i| {
                let t = fb.local(F64);
                fb.assign(b, t, value(i));
                t
            })
            .collect()
    };
    let v = step(&|i| Rvalue::Use(copy_place(at(0, i))));
    let copy = |of: &[Local], i: u32| copy_local(of[(i % N) as usize]);
    let d = step(&|i| bin(BinOp::Sub, copy(&v, i), copy(&v, i + 1)));
    let m = step(&|i| bin(BinOp::Mul, copy(&d, i), copy(&d, i)));
    let s = step(&|i| bin(BinOp::Add, copy(&m, i), copy(&v, i + 5)));
    for i in 0..N {
        fb.push(b, Stmt::Assign(at(1, i), Rvalue::Use(copy(&s, i))));
    }
    fb.ret(b, Operand::Const(Const::Unit, Unit));
    pb.add(fb.finish());
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

/// The assembly clang makes of `ir` with `args`. No SLP vectorizer: it would pair statements up, as
/// many per register as its version likes.
fn assembly(ir: &str, args: &[String]) -> String {
    let mut cmd = crate::clang_search::clang().expect("a clang").command();
    cmd.args(args.iter().filter(|a| *a != "-c"));
    cmd.args(["-S", "-fno-slp-vectorize", "-", "-o", "-"]);
    let asm = run_piped(cmd, ir, "clang").expect("clang compiles it");
    String::from_utf8(asm).expect("assembly is text")
}

/// The accesses to the stack in that code.
fn stack_accesses(ir: &str, args: &[String]) -> usize {
    let asm = assembly(ir, args);
    asm.lines().filter(|l| l.contains("(%rsp)")).count()
}

#[test]
fn x86_code_is_ordered_to_spill_less() {
    if !crate::available() {
        return;
    }
    let target = normalize(X86).unwrap().with_cpu(None).unwrap();
    let ir = emit_ir(&step_by_step(), X86).unwrap();
    let args = optimizing(&target);
    // LLVM's own choice for the target: the order of the IR.
    let written: Vec<String> = (args.iter())
        .map(|a| a.replace("=list-hybrid", "=source"))
        .collect();
    let (ordered, written) = (stack_accesses(&ir, &args), stack_accesses(&ir, &written));
    assert!(
        ordered < written,
        "{ordered} stack accesses, {written} as written"
    );
}

/// `f(x, y) = x + y + 7`: a `lea 7(x,y)`.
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
fn an_address_of_three_parts_is_one_lea_for_a_cpu_level() {
    if !crate::available() {
        return;
    }
    let ir = emit_ir(&additions(), X86).unwrap();
    for cpu in [None, Some("x86-64-v3"), Some("baseline")] {
        let target = normalize(X86).unwrap().with_cpu(cpu).unwrap();
        let asm = assembly(&ir, &optimizing(&target));
        assert!(asm.contains("leaq\t7(%rdi,%rsi), %rax"), "{cpu:?}:\n{asm}");
    }
}

#[test]
fn only_x86_code_is_reordered() {
    let args = |triple: &str, cpu| -> Vec<&str> {
        crate::scheduling::args(&normalize(triple).unwrap().with_cpu(cpu).unwrap()).collect()
    };
    let lea = "-slow-3ops-lea";
    for triple in X86_TARGETS {
        let args = args(triple, None);
        for arg in [
            "-pre-RA-sched=list-hybrid",
            "-disable-sched-physreg-join",
            lea,
        ] {
            assert!(args.contains(&arg), "{triple} {arg}");
        }
    }
    // A named CPU says itself which `lea` is slow.
    let named = args(X86, Some("skylake"));
    assert!(named.contains(&"-pre-RA-sched=list-hybrid") && !named.contains(&lea));
    for other in [
        "aarch64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "wasm32-wasip1",
    ] {
        assert!(args(other, None).is_empty(), "{other}");
    }
}

/// The clang in use here and the pinned zig (`VELT_ZIG`, where a job has it) take the options for
/// every x86-64 target.
#[test]
fn the_options_are_taken_for_every_x86_target() {
    let zig = std::env::var_os("VELT_ZIG").filter(|z| !z.is_empty());
    let zig = zig.map(|z| crate::clang_zig::Clang {
        path: z.into(),
        zig: true,
    });
    for clang in crate::clang_search::clang().into_iter().chain(zig) {
        for triple in X86_TARGETS {
            let target = normalize(triple).unwrap().with_cpu(None).unwrap();
            let taken = crate::scheduling::ask(&clang, None, &target, None);
            assert!(taken, "{clang:?} {triple}");
        }
    }
}
