//! An invariant SIMD operation inside a loop must not run before its feature test (#7936).
//! Compile for both architectures regardless of what the test machine can execute.

use super::{assembly, target};
use crate::tests::builder::*;
use velt_vir::arch::{ArchOp, ROWS};
use velt_vir::simd::{CpuArch, ExtOp, ExtSet, SimdCall};
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

/// The operation of a velt/arch method stays inside a function gated on its feature.
/// Wide inputs and outputs go by address.
fn gated(pb: &mut ProgramBuilder, op: ArchOp, id: usize) -> Callee {
    let (params, ret) = op.signature();
    let ext = pb.ext(&op.symbol(), &params, ret, false);
    let mut fb = FuncBuilder::export(&format!("gated_{id}"), &params, ret);
    let b = fb.block();
    let args = (0..params.len())
        .map(|i| copy_local(fb.param(i as u32)))
        .collect();
    let value = (ret != Unit).then(|| fb.local(ret));
    let end = fb.call(b, Callee::Extern(ext), args, value);
    fb.ret(
        end,
        value
            .map(copy_local)
            .unwrap_or(Operand::Const(Const::Unit, Unit)),
    );
    let mut f = fb.finish();
    f.target = ExtSet::of(op.ext());
    Callee::Func(pb.add(f))
}

/// A loop which calls an opaque predicate, and only on true runs the operation with
/// constant inputs. Either way it goes round again, so the first iteration might
/// never need the instruction. A call consumes each result so it cannot disappear.
fn probe(pb: &mut ProgramBuilder, call: SimdCall, id: usize, test: ExternId, copies: usize) {
    let (params, ret) = call.signature();
    let callee = match call {
        SimdCall::Inst(op) => {
            let name = format!("velt_simd_{}_{}", op.type_name(), op.name());
            Callee::Extern(pb.ext(&name, &params, ret, false))
        }
        SimdCall::Arch(op) => gated(pb, op, id),
        _ => unreachable!(),
    };
    let mut fb = FuncBuilder::export(&format!("probe_{id}"), &[Ptr, V128, U32], Unit);
    let enabled = fb.local(Bool);
    let entry = fb.block();
    let top = fb.block();
    fb.goto(entry, top);
    let branch = fb.call(top, Callee::Extern(test), vec![], Some(enabled));
    let op = fb.block();
    fb.branch(branch, enabled, op, top);
    // Zero copies denotes one use with a loop-invariant parameter instead of a constant.
    let args: Vec<_> = params
        .iter()
        .enumerate()
        .map(|(i, &ty)| match ty {
            V128 if copies == 0 => copy_local(fb.param(1)),
            U32 if copies == 0 => copy_local(fb.param(2)),
            V128 => int(0, V128),
            Ptr if ret == Unit && i + 1 == params.len() => copy_local(fb.param(0)),
            Ptr => Operand::Const(Const::Static(pb.stat(&[3; 64], 64)), Ptr),
            _ => int(7, ty),
        })
        .collect();
    let value = (ret != Unit).then(|| fb.local(ret));
    let sink = value.map(|v| (pb.ext(&format!("consume_{id}"), &[ret], Unit, false), v));
    let mut end = op;
    for _ in 0..copies.max(1) {
        end = fb.call(end, callee.clone(), args.clone(), value);
        if let Some((sink, v)) = sink {
            end = fb.call(end, Callee::Extern(sink), vec![copy_local(v)], None);
        }
    }
    fb.goto(end, top);
    pb.add(fb.finish());
}

fn check(cpu: CpuArch) {
    let Some(clang) = crate::find_clang() else {
        eprintln!("no clang to check SIMD dispatch");
        return;
    };
    for copies in [1, 2, 8, 0] {
        let (triple, _) = target(cpu);
        let mut pb = ProgramBuilder::new();
        let mut main = FuncBuilder::export("velt_main", &[], I32);
        let entry = main.block();
        main.ret(entry, int(0, I32));
        pb.add(main.finish());
        let test = pb.ext("enabled", &[], Bool, false);
        let ops = ExtOp::ALL
            .into_iter()
            .filter(|o| o.ext().arch() == cpu)
            .map(SimdCall::Inst);
        let rows = (0..ROWS.len())
            .map(|i| ArchOp(i as u16))
            .filter(|o| o.ext().arch() == cpu)
            .map(SimdCall::Arch);
        let all: Vec<_> = ops.chain(rows).collect();
        for (i, &call) in all.iter().enumerate() {
            probe(&mut pb, call, i, test, copies);
        }
        let target = crate::target::normalize(triple).unwrap();
        let ir = crate::checked_ir(&pb.finish(), &target, true).unwrap();
        let asm = assembly(&clang, "ir", &ir, triple, "");
        for (i, call) in all.iter().enumerate() {
            let (_, rest) = asm.split_once(&format!("\nprobe_{i}:")).expect("probe");
            let body = rest.split_once(".Lfunc_end").unwrap().0;
            let mut tested = false;
            let mut guarded = false;
            let mut found = false;
            for line in body.lines() {
                let op = line.split_whitespace().next().unwrap_or("");
                tested |= line.contains("enabled");
                guarded |= tested
                    && (matches!(
                        op,
                        "je" | "jne" | "jz" | "jnz" | "cbz" | "cbnz" | "tbz" | "tbnz"
                    ) || op.starts_with("b."));
                let instruction = op.starts_with("sha")
                    || op.starts_with("aes")
                    || op.starts_with("pclmul")
                    || op.starts_with("pmull")
                    || op == "bfdot";
                let boundary = line.contains(&format!("gated_{i}"));
                if instruction || boundary {
                    assert!(
                        guarded,
                        "{call:?} moved before its guard ({copies}):\n{body}"
                    );
                    found |= matches!(call, SimdCall::Inst(_)) && instruction
                        || matches!(call, SimdCall::Arch(_)) && boundary;
                }
            }
            assert!(found, "{call:?} missing ({copies}):\n{body}");
        }
    }
}

#[test]
fn x86_instructions_wait_for_the_feature_test() {
    check(CpuArch::X86_64);
}

#[test]
fn arm_instructions_wait_for_the_feature_test() {
    check(CpuArch::Aarch64);
}

fn x86_body(mut pb: ProgramBuilder, fb: FuncBuilder) -> Option<String> {
    let clang = crate::find_clang()?;
    let mut main = FuncBuilder::export("velt_main", &[], I32);
    let b = main.block();
    main.ret(b, int(0, I32));
    pb.add(main.finish());
    pb.add(fb.finish());
    let (triple, _) = target(CpuArch::X86_64);
    let target = crate::target::normalize(triple).unwrap();
    let ir = crate::checked_ir(&pb.finish(), &target, true).unwrap();
    let asm = assembly(&clang, "ir", &ir, triple, "");
    let (_, rest) = asm.split_once("\nprobe:").expect("probe");
    Some(rest.split_once(".Lfunc_end").unwrap().0.to_owned())
}

#[test]
fn each_feature_has_its_own_guard_for_the_same_input() {
    let mut pb = ProgramBuilder::new();
    let aes = pb.ext("velt_simd_u8x16_aesenc", &[V128, V128], V128, false);
    let sha = pb.ext("velt_simd_u32x4_sha256msg1", &[V128, V128], V128, false);
    let test = pb.ext("has_sha", &[], Bool, false);
    let sink = pb.ext("consume", &[V128], Unit, false);
    let mut fb = FuncBuilder::export("probe", &[V128, Bool], Unit);
    let x = copy_local(fb.param(0));
    let value = fb.local(V128);
    let enabled = fb.local(Bool);
    let entry = fb.block();
    let first = fb.block();
    let out = fb.block();
    fb.branch(entry, fb.param(1), first, out);
    fb.ret(out, Operand::Const(Const::Unit, Unit));
    let args = vec![x.clone(), x];
    let b = fb.call(first, Callee::Extern(aes), args.clone(), Some(value));
    let top = fb.call(b, Callee::Extern(sink), vec![copy_local(value)], None);
    let branch = fb.call(top, Callee::Extern(test), vec![], Some(enabled));
    let second = fb.block();
    fb.branch(branch, enabled, second, top);
    let b = fb.call(second, Callee::Extern(sha), args, Some(value));
    let end = fb.call(b, Callee::Extern(sink), vec![copy_local(value)], None);
    fb.goto(end, top);
    let Some(body) = x86_body(pb, fb) else { return };
    let (before, after) = body.split_once("has_sha").expect("loop test");
    assert!(
        before.contains("aesenc") && !before.contains("sha256msg1"),
        "{body}"
    );
    let (guard, _) = after.split_once("sha256msg1").expect("SHA instruction");
    assert!(
        guard.lines().any(|line| matches!(
            line.split_whitespace().next(),
            Some("je" | "jne" | "jz" | "jnz")
        )),
        "{body}"
    );
}

#[test]
fn the_guard_allows_forwarding_a_store_to_a_load() {
    let mut pb = ProgramBuilder::new();
    let aes = pb.ext("velt_simd_u8x16_aesenc", &[V128, V128], V128, false);
    let mut fb = FuncBuilder::export("probe", &[Ptr, V128], V128);
    let place = deref(fb.param(0), V128);
    let x = copy_local(fb.param(1));
    let value = fb.local(V128);
    let read = fb.local(V128);
    let b = fb.block();
    fb.push(b, Stmt::Assign(place.clone(), Rvalue::Use(x.clone())));
    let b = fb.call(b, Callee::Extern(aes), vec![x.clone(), x], Some(value));
    fb.assign(b, read, Rvalue::Use(Operand::Copy(place.clone())));
    fb.push(b, Stmt::Assign(place, Rvalue::Use(copy_local(value))));
    fb.ret(b, copy_local(read));
    let Some(body) = x86_body(pb, fb) else { return };
    // The returned value should come from the argument. Only the final store remains.
    assert!(body.contains("aesenc"), "{body}");
    assert_eq!(body.matches("(%rdi)").count(), 1, "{body}");
}
