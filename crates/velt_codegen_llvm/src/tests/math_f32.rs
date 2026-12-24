//! The `f32` operations of `Math` (#3375): one instruction where the target has it, else inline
//! code on `f32`s, never a round trip through `double` and never a call of their declaration (no
//! runtime defines it).

use super::builder::*;
use velt_vir::math::MathOp;
use velt_vir::vir::Ty::{F32, I32};
use velt_vir::vir::{Intrinsic, Rvalue};

const OPS: [MathOp; 8] = [
    MathOp::FloorF32,
    MathOp::CeilF32,
    MathOp::TruncF32,
    MathOp::RoundF32,
    MathOp::AbsF32,
    MathOp::SignF32,
    MathOp::MinF32,
    MathOp::MaxF32,
];

/// The IR of a program that applies each operation to an `f32`.
fn ir(triple: &str) -> String {
    let mut pb = ProgramBuilder::new();
    let mut fb = FuncBuilder::export("velt_main", &[], I32);
    let (x, r) = (fb.local(F32), fb.local(F32));
    let b = fb.block();
    fb.assign(b, x, Rvalue::Use(float(1.5, F32)));
    for op in OPS {
        let (params, ret) = op.signature();
        pb.ext(op.symbol(), params, ret, false);
        let args = params.iter().map(|_| copy_local(x)).collect();
        fb.assign(b, r, Rvalue::Intrinsic(Intrinsic::Math(op), args));
    }
    fb.ret(b, int(0, I32));
    pb.add(fb.finish());
    crate::emit_ir(&pb.finish(), triple).expect("IR")
}

#[test]
fn f32_math_stays_in_f32() {
    for triple in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
        let ir = ir(triple);
        for op in OPS {
            let name = op.name();
            assert!(
                ir.contains(&format!("call float @velt.{name}(float %")),
                "{triple}: no {name} in\n{ir}"
            );
            assert!(!ir.contains(&format!("@\"{}\"(", op.symbol())), "{ir}");
        }
        assert!(!ir.contains("fpext") && !ir.contains("fptrunc"), "{ir}");
    }
}

/// arm64 has a minimum and a maximum as JavaScript defines them; x86-64 has not.
#[test]
fn f32_minimum_is_one_instruction_where_there_is_one() {
    assert!(ir("aarch64-apple-darwin").contains("call float @llvm.minimum.f32("));
    assert!(!ir("x86_64-unknown-linux-gnu").contains("@llvm.minimum.f32"));
}
