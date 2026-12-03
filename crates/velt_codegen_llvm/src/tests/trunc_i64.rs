//! `Intrinsic::TruncI64` (#4315): the bare `cvttsd2si` on x86-64, which needs none of the
//! compares and selects saturating costs there; the saturating conversion elsewhere.

use super::builder::*;
use velt_vir::vir::Ty::*;
use velt_vir::vir::*;

use crate::emit_ir;

/// `velt_main` truncating a `double` and a `float` with `Intrinsic::TruncI64`.
fn truncating() -> Program {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let b = fb.block();
    let (d, f, i, j) = (fb.local(F64), fb.local(F32), fb.local(I64), fb.local(I64));
    fb.assign(b, d, Rvalue::Use(float(1e30, F64)));
    fb.assign(b, f, Rvalue::Use(float(-1e30, F32)));
    let trunc = |f32| Intrinsic::TruncI64 { f32 };
    fb.assign(b, i, Rvalue::Intrinsic(trunc(false), vec![copy_local(d)]));
    fb.assign(b, j, Rvalue::Intrinsic(trunc(true), vec![copy_local(f)]));
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    pb.finish()
}

#[test]
fn x86_64_truncates_with_the_bare_conversion() {
    let ir = emit_ir(&truncating(), "x86_64-unknown-linux-gnu").expect("emit_ir");
    for needle in [
        "declare i64 @llvm.x86.sse2.cvttsd2si64(<2 x double>)",
        "declare i64 @llvm.x86.sse.cvttss2si64(<4 x float>)",
        "insertelement <2 x double> poison, double ",
        "call i64 @llvm.x86.sse2.cvttsd2si64(<2 x double> ",
        "call i64 @llvm.x86.sse.cvttss2si64(<4 x float> ",
    ] {
        assert!(ir.contains(needle), "missing `{needle}` in\n{ir}");
    }
    assert!(!ir.contains("fptosi"), "{ir}");
}

#[test]
fn elsewhere_the_conversion_saturates() {
    for target in ["aarch64-unknown-linux-gnu", "wasm32-wasip1"] {
        let ir = emit_ir(&truncating(), target).expect("emit_ir");
        for needle in [
            "call i64 @llvm.fptosi.sat.i64.f64(double ",
            "call i64 @llvm.fptosi.sat.i64.f32(float ",
        ] {
            assert!(ir.contains(needle), "{target}: missing `{needle}` in\n{ir}");
        }
        assert!(!ir.contains("llvm.x86"), "{target}: {ir}");
    }
}
