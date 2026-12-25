//! `Math.floor`, `Math.ceil`, `Math.trunc` and `Math.round` inline (#535).
//!
//! Cranelift's `floor`/`ceil`/`trunc` are one instruction on aarch64 and on x86-64 with SSE4.1;
//! on baseline x86-64 (any target given as a triple, which gets no host CPU features) they
//! become calls into the C runtime. There they round through a conversion to `i64` instead:
//! for |x| < 2^52 truncating to an integer and back is exact, a comparison with `x` corrects
//! the direction, and `fcopysign` restores the sign of a zero result (`Math.ceil(-0.5)` is
//! `-0`). Larger values, infinities and NaN are already integral and are returned as they are.
//!
//! `Math.round` (ties toward +Infinity) is `floor` plus one comparison: `x - floor(x)` is exact
//! for every finite double, and `fcopysign` gives `-0` for inputs in `[-0.5, -0]`, as in JS.
//!
//! An `f32` is rounded the same way in `f32` (`MathOp::FloorF32` and the others), through an
//! `i32` below 2^23: the bits of the double's result, for every `f32`
//! (bench/math_f32/exhaustive.velt). There `x - floor(x)` can round, only for `x` in (-0.5, 0),
//! where it stays above 0.5, as the exact difference is.

use cranelift_codegen::ir::condcodes::FloatCC;
use cranelift_codegen::ir::{self, types, InstBuilder};
use cranelift_codegen::isa::TargetIsa;
use target_lexicon::Architecture;

use super::Translator;

pub(super) use velt_vir::math::Rounding;

impl Translator<'_, '_> {
    /// `x` (an `f64` or an `f32`) rounded as `how` says.
    pub(super) fn round_float(&mut self, x: ir::Value, how: Rounding) -> ir::Value {
        if how == Rounding::Round {
            return self.js_round(x);
        }
        if self.rounding_instructions {
            let ins = self.builder.ins();
            return match how {
                Rounding::Floor => ins.floor(x),
                Rounding::Ceil => ins.ceil(x),
                _ => ins.trunc(x),
            };
        }
        self.round_by_conversion(x, how)
    }

    fn round_by_conversion(&mut self, x: ir::Value, how: Rounding) -> ir::Value {
        let ty = self.builder.func.dfg.value_type(x);
        // From `limit` on every value is whole; below it an integer of the type's size holds it.
        let (int, limit) = match ty {
            types::F32 => (types::I32, 8_388_608.0),
            _ => (types::I64, 4_503_599_627_370_496.0),
        };
        let limit = self.float_const(ty, limit);
        let b = &mut self.builder;
        let a = b.ins().fabs(x);
        let small = b.ins().fcmp(FloatCC::LessThan, a, limit);
        let i = b.ins().fcvt_to_sint_sat(int, x);
        let t = b.ins().fcvt_from_sint(ty, i);
        let step = match how {
            Rounding::Floor => Some((FloatCC::GreaterThan, -1.0)),
            Rounding::Ceil => Some((FloatCC::LessThan, 1.0)),
            _ => None,
        };
        let r = match step {
            Some((cc, one)) => {
                let off = b.ins().fcmp(cc, t, x);
                let one = self.float_const(ty, one);
                let zero = self.float_const(ty, 0.0);
                let b = &mut self.builder;
                let adj = b.ins().select(off, one, zero);
                b.ins().fadd(t, adj)
            }
            None => t,
        };
        let b = &mut self.builder;
        let signed = b.ins().fcopysign(r, x);
        b.ins().select(small, signed, x)
    }

    /// `v`, exact in `ty` (`F32` or `F64`), as a constant of it.
    fn float_const(&mut self, ty: ir::Type, v: f64) -> ir::Value {
        match ty {
            types::F32 => self.builder.ins().f32const(v as f32),
            _ => self.builder.ins().f64const(v),
        }
    }

    fn js_round(&mut self, x: ir::Value) -> ir::Value {
        let f = self.round_float(x, Rounding::Floor);
        let ty = self.builder.func.dfg.value_type(x);
        let (half, one) = (self.float_const(ty, 0.5), self.float_const(ty, 1.0));
        let b = &mut self.builder;
        let d = b.ins().fsub(x, f);
        let up = b.ins().fcmp(FloatCC::GreaterThanOrEqual, d, half);
        let f1 = b.ins().fadd(f, one);
        let r = b.ins().select(up, f1, f);
        b.ins().fcopysign(r, x)
    }
}

/// Whether `isa` has `floor`/`ceil`/`trunc` instructions: everything but x86-64 without SSE4.1.
pub(super) fn has_rounding_instructions(isa: &dyn TargetIsa) -> bool {
    if !matches!(isa.triple().architecture, Architecture::X86_64) {
        return true;
    }
    isa.isa_flags()
        .iter()
        .any(|f| f.name == "has_sse41" && f.as_bool() == Some(true))
}
