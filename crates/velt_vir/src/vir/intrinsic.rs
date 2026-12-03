//! `Rvalue::Intrinsic`'s operations (vir.rs invariant 12, #1981).

use super::Ty;

/// A pure operation `Rvalue::Intrinsic` computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    /// A scalar math operation of the runtime (`crate::math`), computed inline or through its
    /// runtime function, which backends call as an ordinary function.
    Math(crate::math::MathOp),
    /// A float (`F64`, or `F32` when `f32`) truncated toward zero to an `I64` with no
    /// saturation (vir.rs invariant 12): exact when the float is in `i64`'s range, else (`NaN`,
    /// out of range) a value the target defines, the same in every backend for one target
    /// (x86-64: `i64::MIN`, what `cvttsd2si` gives; elsewhere: the saturated value). Only the
    /// hash of a number key uses it, which needs a value consistent within one process, not
    /// one value on every target. Never folded or interpreted for such an operand.
    TruncI64 { f32: bool },
}

impl Intrinsic {
    /// The operand types and the result type.
    pub fn signature(self) -> (&'static [Ty], Ty) {
        match self {
            Intrinsic::Math(op) => op.signature(),
            Intrinsic::TruncI64 { f32: false } => (&[Ty::F64], Ty::I64),
            Intrinsic::TruncI64 { f32: true } => (&[Ty::F32], Ty::I64),
        }
    }

    /// Its name in debug dumps (`math.sqrt`).
    pub fn name(self) -> String {
        match self {
            Intrinsic::Math(op) => format!("math.{}", op.name()),
            Intrinsic::TruncI64 { f32: false } => "trunc_i64.f64".to_string(),
            Intrinsic::TruncI64 { f32: true } => "trunc_i64.f32".to_string(),
        }
    }

    /// The value of [`Intrinsic::TruncI64`] on `v` where every target agrees: `v` truncated,
    /// when it is in `i64`'s range; `None` for `NaN` and out of range (target-defined).
    pub fn trunc_i64(v: f64) -> Option<i64> {
        // -2^63 is in range; 2^63 is the first value above it.
        let lo = i64::MIN as f64;
        (v >= lo && v < -lo).then_some(v as i64)
    }
}
