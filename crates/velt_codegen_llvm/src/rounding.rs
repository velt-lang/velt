//! `Math.floor`, `Math.ceil`, `Math.trunc` and `Math.round` as inline code (#535).
//!
//! On aarch64 and WebAssembly `llvm.floor`/`llvm.ceil`/`llvm.trunc` are one instruction. The
//! baseline x86-64 CPU that release builds target has no SSE4.1 `roundsd`, so there they would
//! be calls into the C runtime; instead `@velt.floor` & co. round through a conversion to `i64`:
//! for |x| < 2^52 truncating to an integer and back is exact, a comparison with `x` corrects
//! the direction, and `copysign` restores the sign of a zero result (`Math.ceil(-0.5)` is `-0`).
//! Larger values, infinities and NaN are already integral and are returned as they are. The
//! out-of-range conversion is poison only on the path the final `select` discards.
//!
//! `Math.round` (ties toward +Infinity) is `floor` plus one comparison: `x - floor(x)` is exact
//! for every finite double, and `copysign` gives `-0` for inputs in `[-0.5, -0]`, as in JS.

use velt_vir::math::Rounding;

/// The helpers' shared declarations (each one line, so equal lines from different helpers
/// coincide in the module's set of definitions).
const FABS: &str = "declare double @llvm.fabs.f64(double)";
const COPYSIGN: &str = "declare double @llvm.copysign.f64(double, double)";
const FLOOR_INTRINSIC: &str = "declare double @llvm.floor.f64(double)";

const FLOOR: &str = "define internal double @velt.floor(double %x) alwaysinline nounwind {
  %a = call double @llvm.fabs.f64(double %x)
  %small = fcmp olt double %a, 0x4330000000000000
  %i = fptosi double %x to i64
  %t = sitofp i64 %i to double
  %over = fcmp ogt double %t, %x
  %adj = select i1 %over, double 1.0, double 0.0
  %f = fsub double %t, %adj
  %s = call double @llvm.copysign.f64(double %f, double %x)
  %r = select i1 %small, double %s, double %x
  ret double %r
}";

const CEIL: &str = "define internal double @velt.ceil(double %x) alwaysinline nounwind {
  %a = call double @llvm.fabs.f64(double %x)
  %small = fcmp olt double %a, 0x4330000000000000
  %i = fptosi double %x to i64
  %t = sitofp i64 %i to double
  %under = fcmp olt double %t, %x
  %adj = select i1 %under, double 1.0, double 0.0
  %f = fadd double %t, %adj
  %s = call double @llvm.copysign.f64(double %f, double %x)
  %r = select i1 %small, double %s, double %x
  ret double %r
}";

const TRUNC: &str = "define internal double @velt.trunc(double %x) alwaysinline nounwind {
  %a = call double @llvm.fabs.f64(double %x)
  %small = fcmp olt double %a, 0x4330000000000000
  %i = fptosi double %x to i64
  %t = sitofp i64 %i to double
  %s = call double @llvm.copysign.f64(double %t, double %x)
  %r = select i1 %small, double %s, double %x
  ret double %r
}";

/// `Math.round` over `@velt.floor` (x86-64).
const ROUND_BY_CONVERSION: &str =
    "define internal double @velt.round(double %x) alwaysinline nounwind {
  %f = call double @velt.floor(double %x)
  %d = fsub double %x, %f
  %up = fcmp oge double %d, 0.5
  %f1 = fadd double %f, 1.0
  %r = select i1 %up, double %f1, double %f
  %s = call double @llvm.copysign.f64(double %r, double %x)
  ret double %s
}";

/// `Math.round` over `llvm.floor` (one instruction on the other targets).
const ROUND: &str = "define internal double @velt.round(double %x) alwaysinline nounwind {
  %f = call double @llvm.floor.f64(double %x)
  %d = fsub double %x, %f
  %up = fcmp oge double %d, 0.5
  %f1 = fadd double %f, 1.0
  %r = select i1 %up, double %f1, double %f
  %s = call double @llvm.copysign.f64(double %r, double %x)
  ret double %s
}";

/// The same roundings of an `f32` (`MathOp::FloorF32` and the others), computed in `f32`: by
/// conversion through an `i32` below 2^23, which LLVM vectorizes on SSE2 (`cvttps2dq`). The bits
/// are the double's result rounded, for every `f32` (bench/math_f32/exhaustive.velt):
/// `x - floor(x)` can round only for `x` in (-0.5, 0), where it stays above 0.5.
const FABS_F32: &str = "declare float @llvm.fabs.f32(float)";
const COPYSIGN_F32: &str = "declare float @llvm.copysign.f32(float, float)";
const FLOOR_F32_INTRINSIC: &str = "declare float @llvm.floor.f32(float)";
const CEIL_F32_INTRINSIC: &str = "declare float @llvm.ceil.f32(float)";
const TRUNC_F32_INTRINSIC: &str = "declare float @llvm.trunc.f32(float)";

const FLOOR_F32: &str = "define internal float @velt.floor_f32(float %x) alwaysinline nounwind {
  %a = call float @llvm.fabs.f32(float %x)
  %small = fcmp olt float %a, 8388608.0
  %i = fptosi float %x to i32
  %t = sitofp i32 %i to float
  %over = fcmp ogt float %t, %x
  %adj = select i1 %over, float 1.0, float 0.0
  %f = fsub float %t, %adj
  %s = call float @llvm.copysign.f32(float %f, float %x)
  %r = select i1 %small, float %s, float %x
  ret float %r
}";
const FLOOR_F32_ONE: &str =
    "define internal float @velt.floor_f32(float %x) alwaysinline nounwind {
  %r = call float @llvm.floor.f32(float %x)
  ret float %r
}";
const CEIL_F32: &str = "define internal float @velt.ceil_f32(float %x) alwaysinline nounwind {
  %a = call float @llvm.fabs.f32(float %x)
  %small = fcmp olt float %a, 8388608.0
  %i = fptosi float %x to i32
  %t = sitofp i32 %i to float
  %under = fcmp olt float %t, %x
  %adj = select i1 %under, float 1.0, float 0.0
  %f = fadd float %t, %adj
  %s = call float @llvm.copysign.f32(float %f, float %x)
  %r = select i1 %small, float %s, float %x
  ret float %r
}";
const CEIL_F32_ONE: &str = "define internal float @velt.ceil_f32(float %x) alwaysinline nounwind {
  %r = call float @llvm.ceil.f32(float %x)
  ret float %r
}";
const TRUNC_F32: &str = "define internal float @velt.trunc_f32(float %x) alwaysinline nounwind {
  %a = call float @llvm.fabs.f32(float %x)
  %small = fcmp olt float %a, 8388608.0
  %i = fptosi float %x to i32
  %t = sitofp i32 %i to float
  %s = call float @llvm.copysign.f32(float %t, float %x)
  %r = select i1 %small, float %s, float %x
  ret float %r
}";
const TRUNC_F32_ONE: &str =
    "define internal float @velt.trunc_f32(float %x) alwaysinline nounwind {
  %r = call float @llvm.trunc.f32(float %x)
  ret float %r
}";
const ROUND_F32: &str = "define internal float @velt.round_f32(float %x) alwaysinline nounwind {
  %f = call float @velt.floor_f32(float %x)
  %d = fsub float %x, %f
  %up = fcmp oge float %d, 0.5
  %f1 = fadd float %f, 1.0
  %r = select i1 %up, float %f1, float %f
  %s = call float @llvm.copysign.f32(float %r, float %x)
  ret float %s
}";

/// The helper that rounds an `f32` as `how`, with the definitions it needs (as [`helper`]; one
/// on every target).
pub(crate) fn helper_f32(
    how: Rounding,
    by_conversion: bool,
) -> (&'static str, &'static [&'static str]) {
    match (how, by_conversion) {
        (Rounding::Floor, true) => ("@velt.floor_f32", &[FABS_F32, COPYSIGN_F32, FLOOR_F32]),
        (Rounding::Floor, false) => ("@velt.floor_f32", &[FLOOR_F32_INTRINSIC, FLOOR_F32_ONE]),
        (Rounding::Ceil, true) => ("@velt.ceil_f32", &[FABS_F32, COPYSIGN_F32, CEIL_F32]),
        (Rounding::Ceil, false) => ("@velt.ceil_f32", &[CEIL_F32_INTRINSIC, CEIL_F32_ONE]),
        (Rounding::Trunc, true) => ("@velt.trunc_f32", &[FABS_F32, COPYSIGN_F32, TRUNC_F32]),
        (Rounding::Trunc, false) => ("@velt.trunc_f32", &[TRUNC_F32_INTRINSIC, TRUNC_F32_ONE]),
        (Rounding::Round, true) => (
            "@velt.round_f32",
            &[FABS_F32, COPYSIGN_F32, FLOOR_F32, ROUND_F32],
        ),
        (Rounding::Round, false) => (
            "@velt.round_f32",
            &[FLOOR_F32_INTRINSIC, COPYSIGN_F32, FLOOR_F32_ONE, ROUND_F32],
        ),
    }
}

/// The helper that computes the rounding `how` inline, with
/// the definitions it needs: `Math.round` on every target, `floor`/`ceil`/`trunc` where they
/// round by conversion (`by_conversion`, x86-64; elsewhere they are LLVM intrinsics,
/// `runtime::math_intrinsic`).
pub(crate) fn helper(
    how: Rounding,
    by_conversion: bool,
) -> Option<(&'static str, &'static [&'static str])> {
    Some(match (how, by_conversion) {
        (Rounding::Round, true) => ("@velt.round", &[FABS, COPYSIGN, FLOOR, ROUND_BY_CONVERSION]),
        (Rounding::Round, false) => ("@velt.round", &[FLOOR_INTRINSIC, COPYSIGN, ROUND]),
        (Rounding::Floor, true) => ("@velt.floor", &[FABS, COPYSIGN, FLOOR]),
        (Rounding::Ceil, true) => ("@velt.ceil", &[FABS, COPYSIGN, CEIL]),
        (Rounding::Trunc, true) => ("@velt.trunc", &[FABS, COPYSIGN, TRUNC]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_by_target() {
        assert_eq!(helper(Rounding::Floor, true).unwrap().0, "@velt.floor");
        assert!(helper(Rounding::Floor, false).is_none());
        let (_, defs) = helper(Rounding::Round, false).unwrap();
        assert!(defs.contains(&FLOOR_INTRINSIC) && !defs.contains(&FLOOR));
        let (_, defs) = helper(Rounding::Round, true).unwrap();
        assert!(defs.contains(&FLOOR) && !defs.contains(&FLOOR_INTRINSIC));
    }
}
