//! The scalar math operations: what each `velt_math_*` extern means (rt_abi.md "Math"), and
//! what every runtime function may do to memory
//! ([`Effects`]).
//!
//! None of them is a runtime function: every backend emits each inline (one instruction or a
//! short sequence), as the SIMD externs, and [`MathOp::eval`] is the reference for what each
//! computes. Optimizers treat all of them as arithmetic. This module
//! is the one place that says which symbols those are, with their signatures: backends and
//! passes match on [`MathOp`], not on symbol strings, and the verifier rejects one of these
//! externs whose signature is not its operation's.

use crate::vir::{ExternFn, Ty};

/// The f16/bf16 conversions' reference (`velt_common::half`, which sema shares for literals).
pub use velt_common::half;

/// A scalar math operation of the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathOp {
    /// `(f64) -> f64`: `Math.sqrt`.
    Sqrt,
    /// `(f64) -> f64`: `Math.floor`.
    Floor,
    /// `(f64) -> f64`: `Math.ceil`.
    Ceil,
    /// `(f64) -> f64`: `Math.round`, ties toward +Infinity, `-0` for `[-0.5, -0]` (JS's, not
    /// C's `round`).
    Round,
    /// `(f64) -> f64`: `Math.trunc`.
    Trunc,
    /// `(f64) -> f64`: `Math.abs`.
    Abs,
    /// `(f64) -> u64`: the IEEE 754 bits, `x.toBits()`.
    F64Bits,
    /// `(u64) -> f64`: the double with those bits, `f64.fromBits(b)`.
    BitsF64,
    /// `(u64, u64) -> u64`: the high 64 bits of the 128-bit product, `Math.umulh`.
    Umulh,
    /// `(f64) -> i32`: JS's ToInt32.
    ToInt32,
    /// `(i32, i32) -> i32`: JS's `(a * b) | 0` on int32 numbers.
    MulInt32,
    /// `(i32, f64) -> i32`: JS's `(a + x) | 0` for an int32 `a`.
    AddInt32,
    /// `(i32) -> i32`: `Math.clz32` of a ToInt32 value (32 for 0).
    Clz32,
    /// `(u64) -> u64`: leading zero bits (64 for 0), `x.leadingZeros()`.
    Clz64,
    /// `(u64) -> u64`: trailing zero bits (64 for 0), `x.trailingZeros()`.
    Ctz64,
    /// `(u64) -> u64`: set bits, `x.countOnes()`.
    Popcount64,
    /// `(f32) -> u32`: the IEEE 754 bits, `x.toBits()`.
    F32Bits,
    /// `(u32) -> f32`: the float with those bits, `f32.fromBits(b)`.
    BitsF32,
    /// `(u16) -> f32`: the f16 with those bits, widened (exact; [`half`]).
    F16ToF32,
    /// `(f32) -> u16`: the bits of the nearest f16.
    F32ToF16,
    /// `(f64) -> u16`: the bits of the nearest f16, rounded once.
    F64ToF16,
    /// `(u16) -> f32`: the bf16 with those bits, widened (exact).
    Bf16ToF32,
    /// `(f32) -> u16`: the bits of the nearest bf16.
    F32ToBf16,
    /// `(f64) -> u16`: the bits of the nearest bf16, rounded once.
    F64ToBf16,
    /// `(i64) -> u16`: the bits of the bf16 nearest the integer, rounded once.
    I64ToBf16,
    /// `(u64) -> u16`: the bits of the bf16 nearest the integer, rounded once.
    U64ToBf16,
    /// `(u16) -> u16`: an `f16`'s bits, `w.toBits()` (the identity: the value is its bits).
    F16Bits,
    /// `(u16) -> u16`: the `f16` with those bits, `f16.fromBits(b)` (the identity).
    BitsF16,
    /// `(u16) -> u16`: a `bf16`'s bits (the identity).
    Bf16Bits,
    /// `(u16) -> u16`: the `bf16` with those bits (the identity).
    BitsBf16,
    /// `(f32) -> f32`: the correctly rounded square root of an `f32`.
    /// Lowering emits it for `Math.sqrt` of an `f16`/`bf16` stored to the same format, where it
    /// rounds as the f64 square root does (`lower/half.rs`).
    SqrtF32,
    /// `(f64, f64, f64) -> f64`: `a * b + c` rounded once (IEEE 754's fusedMultiplyAdd, C's
    /// `fma`): one instruction where the target has FMA (arm64, x86-64 with
    /// `--cpu x86-64-v3`), C's `fma` elsewhere. std's `pow` is built on it
    /// (std/lang/math/fma.velt).
    FmaF64,
    /// `(f32) -> f32`: `Math.floor` of an `f32`. This and the operations below give the bits of
    /// the f64 operation rounded once (`Math.fround(Math.floor(x))`), computed in `f32`.
    FloorF32,
    /// `(f32) -> f32`: `Math.ceil` of an `f32`.
    CeilF32,
    /// `(f32) -> f32`: `Math.trunc` of an `f32`.
    TruncF32,
    /// `(f32) -> f32`: `Math.round` of an `f32` (as [`MathOp::Round`]).
    RoundF32,
    /// `(f32) -> f32`: `Math.abs` of an `f32`.
    AbsF32,
    /// `(f32) -> f32`: `Math.sign` of an `f32`: -1, 0 or 1; `-0` and NaN as they are.
    SignF32,
    /// `(f32, f32) -> f32`: `Math.min` of two `f32`s: NaN if either is, `-0` below `0`.
    MinF32,
    /// `(f32, f32) -> f32`: `Math.max` of two `f32`s: NaN if either is, `0` above `-0`.
    MaxF32,
}

impl MathOp {
    /// Every operation.
    pub const ALL: [MathOp; 40] = [
        MathOp::Sqrt,
        MathOp::Floor,
        MathOp::Ceil,
        MathOp::Round,
        MathOp::Trunc,
        MathOp::Abs,
        MathOp::F64Bits,
        MathOp::BitsF64,
        MathOp::Umulh,
        MathOp::ToInt32,
        MathOp::MulInt32,
        MathOp::AddInt32,
        MathOp::Clz32,
        MathOp::Clz64,
        MathOp::Ctz64,
        MathOp::Popcount64,
        MathOp::F32Bits,
        MathOp::BitsF32,
        MathOp::F16ToF32,
        MathOp::F32ToF16,
        MathOp::F64ToF16,
        MathOp::Bf16ToF32,
        MathOp::F32ToBf16,
        MathOp::F64ToBf16,
        MathOp::I64ToBf16,
        MathOp::U64ToBf16,
        MathOp::F16Bits,
        MathOp::BitsF16,
        MathOp::Bf16Bits,
        MathOp::BitsBf16,
        MathOp::SqrtF32,
        MathOp::FmaF64,
        MathOp::FloorF32,
        MathOp::CeilF32,
        MathOp::TruncF32,
        MathOp::RoundF32,
        MathOp::AbsF32,
        MathOp::SignF32,
        MathOp::MinF32,
        MathOp::MaxF32,
    ];

    /// The extern's symbol.
    pub const fn symbol(self) -> &'static str {
        match self {
            MathOp::Sqrt => "velt_math_sqrt",
            MathOp::Floor => "velt_math_floor",
            MathOp::Ceil => "velt_math_ceil",
            MathOp::Round => "velt_math_round",
            MathOp::Trunc => "velt_math_trunc",
            MathOp::Abs => "velt_math_fabs",
            MathOp::F64Bits => "velt_math_f64_bits",
            MathOp::BitsF64 => "velt_math_bits_f64",
            MathOp::Umulh => "velt_math_umulh",
            MathOp::ToInt32 => "velt_math_to_int32",
            MathOp::MulInt32 => "velt_math_mul_int32",
            MathOp::AddInt32 => "velt_math_add_int32",
            MathOp::Clz32 => "velt_math_clz32",
            MathOp::Clz64 => "velt_math_clz64",
            MathOp::Ctz64 => "velt_math_ctz64",
            MathOp::Popcount64 => "velt_math_popcount64",
            MathOp::F32Bits => "velt_math_f32_bits",
            MathOp::BitsF32 => "velt_math_bits_f32",
            MathOp::F16ToF32 => "velt_math_f16_to_f32",
            MathOp::F32ToF16 => "velt_math_f32_to_f16",
            MathOp::F64ToF16 => "velt_math_f64_to_f16",
            MathOp::Bf16ToF32 => "velt_math_bf16_to_f32",
            MathOp::F32ToBf16 => "velt_math_f32_to_bf16",
            MathOp::F64ToBf16 => "velt_math_f64_to_bf16",
            MathOp::I64ToBf16 => "velt_math_i64_to_bf16",
            MathOp::U64ToBf16 => "velt_math_u64_to_bf16",
            MathOp::F16Bits => "velt_math_f16_bits",
            MathOp::BitsF16 => "velt_math_bits_f16",
            MathOp::Bf16Bits => "velt_math_bf16_bits",
            MathOp::BitsBf16 => "velt_math_bits_bf16",
            MathOp::SqrtF32 => "velt_math_sqrt_f32",
            MathOp::FmaF64 => "velt_math_fma_f64",
            MathOp::FloorF32 => "velt_math_floor_f32",
            MathOp::CeilF32 => "velt_math_ceil_f32",
            MathOp::TruncF32 => "velt_math_trunc_f32",
            MathOp::RoundF32 => "velt_math_round_f32",
            MathOp::AbsF32 => "velt_math_fabs_f32",
            MathOp::SignF32 => "velt_math_sign_f32",
            MathOp::MinF32 => "velt_math_min_f32",
            MathOp::MaxF32 => "velt_math_max_f32",
        }
    }

    /// The operation's name: the symbol without its `velt_math_` prefix (`sqrt`, `to_int32`,
    /// `f32_bits`).
    pub fn name(self) -> &'static str {
        let s = self.symbol();
        s.strip_prefix("velt_math_").unwrap_or(s)
    }

    /// The operation the extern `symbol` is, if it is one.
    pub fn of_symbol(symbol: &str) -> Option<MathOp> {
        MathOp::ALL.into_iter().find(|op| op.symbol() == symbol)
    }

    /// The operation the extern `e` is, if it is one with the operation's signature (which the
    /// verifier guarantees for every extern of a verified program).
    pub fn of_extern(e: &ExternFn) -> Option<MathOp> {
        let op = MathOp::of_symbol(&e.symbol)?;
        let (params, ret) = op.signature();
        (e.params.as_slice() == params && e.ret == ret && !e.noreturn).then_some(op)
    }

    /// The VIR signature the extern must have (no allocation: backends and passes ask for it
    /// at every call of an extern).
    pub fn signature(self) -> (&'static [Ty], Ty) {
        use Ty::{F32, F64, I32, I64, U16, U32, U64};
        match self {
            MathOp::Sqrt
            | MathOp::Floor
            | MathOp::Ceil
            | MathOp::Round
            | MathOp::Trunc
            | MathOp::Abs => (&[F64], F64),
            MathOp::F64Bits => (&[F64], U64),
            MathOp::BitsF64 => (&[U64], F64),
            MathOp::Umulh => (&[U64, U64], U64),
            MathOp::ToInt32 => (&[F64], I32),
            MathOp::MulInt32 => (&[I32, I32], I32),
            MathOp::AddInt32 => (&[I32, F64], I32),
            MathOp::Clz32 => (&[I32], I32),
            MathOp::Clz64 | MathOp::Ctz64 | MathOp::Popcount64 => (&[U64], U64),
            MathOp::F32Bits => (&[F32], U32),
            MathOp::BitsF32 => (&[U32], F32),
            MathOp::SqrtF32
            | MathOp::FloorF32
            | MathOp::CeilF32
            | MathOp::TruncF32
            | MathOp::RoundF32
            | MathOp::AbsF32
            | MathOp::SignF32 => (&[F32], F32),
            MathOp::MinF32 | MathOp::MaxF32 => (&[F32, F32], F32),
            MathOp::FmaF64 => (&[F64, F64, F64], F64),
            MathOp::F16ToF32 | MathOp::Bf16ToF32 => (&[U16], F32),
            MathOp::F32ToF16 | MathOp::F32ToBf16 => (&[F32], U16),
            MathOp::F64ToF16 | MathOp::F64ToBf16 => (&[F64], U16),
            MathOp::I64ToBf16 => (&[I64], U16),
            MathOp::U64ToBf16 => (&[U64], U16),
            MathOp::F16Bits | MathOp::BitsF16 | MathOp::Bf16Bits | MathOp::BitsBf16 => {
                (&[U16], U16)
            }
        }
    }

    /// The rounding `Math.floor`, `ceil`, `trunc` or `round` does, if this is one of them.
    pub fn rounding(self) -> Option<Rounding> {
        Some(match self {
            MathOp::Floor => Rounding::Floor,
            MathOp::Ceil => Rounding::Ceil,
            MathOp::Trunc => Rounding::Trunc,
            MathOp::Round => Rounding::Round,
            _ => return None,
        })
    }

    /// The rounding an `f32` operation does ([`MathOp::FloorF32`] and the others), if this is one.
    pub fn rounding_f32(self) -> Option<Rounding> {
        Some(match self {
            MathOp::FloorF32 => Rounding::Floor,
            MathOp::CeilF32 => Rounding::Ceil,
            MathOp::TruncF32 => Rounding::Trunc,
            MathOp::RoundF32 => Rounding::Round,
            _ => return None,
        })
    }

    /// The operation on an `f32` that gives the bits of this one on the same value as an `f64`,
    /// rounded to `f32`, if there is one.
    pub fn on_f32(self) -> Option<MathOp> {
        Some(match self {
            MathOp::Sqrt => MathOp::SqrtF32,
            MathOp::Floor => MathOp::FloorF32,
            MathOp::Ceil => MathOp::CeilF32,
            MathOp::Trunc => MathOp::TruncF32,
            MathOp::Round => MathOp::RoundF32,
            MathOp::Abs => MathOp::AbsF32,
            _ => return None,
        })
    }
}

impl MathOp {
    /// The operation on constants, for folding: each argument and the result as the bits of its
    /// type ([`MathOp::signature`]) zero-extended to 64 (an `i32` is its 32-bit pattern, an
    /// `f32` and an `f64` their IEEE 754 bits). The reference for what each operation computes,
    /// which backends' inline code matches (velt_codegen_cl's `math_ops` test compares the two
    /// on edge and random values). `None` where folding could differ from running: a NaN
    /// argument or result of a double operation (a NaN's bits depend on the instruction that
    /// makes it).
    pub fn eval(self, args: &[u64]) -> Option<u64> {
        let f = |i: usize| args.get(i).map(|&b| f64::from_bits(b));
        let i32_ = |i: usize| args.get(i).map(|&b| b as u32 as i32);
        let u = |i: usize| args.get(i).copied();
        let double = |x: f64| (!x.is_nan()).then(|| x.to_bits());
        let int32 = |x: i32| Some(u64::from(x as u32));
        if args.len() != self.signature().0.len() {
            return None;
        }
        match self {
            MathOp::Sqrt
            | MathOp::Floor
            | MathOp::Ceil
            | MathOp::Round
            | MathOp::Trunc
            | MathOp::Abs => {
                let x = f(0).filter(|x| !x.is_nan())?;
                double(match self {
                    MathOp::Sqrt => x.sqrt(),
                    MathOp::Floor => x.floor(),
                    MathOp::Ceil => x.ceil(),
                    MathOp::Trunc => x.trunc(),
                    MathOp::Abs => x.abs(),
                    _ => js_round(x),
                })
            }
            MathOp::F64Bits => u(0).filter(|&b| !f64::from_bits(b).is_nan()),
            MathOp::BitsF64 => double(f64::from_bits(u(0)?)),
            MathOp::Umulh => Some(((u128::from(u(0)?) * u128::from(u(1)?)) >> 64) as u64),
            MathOp::ToInt32 => int32(to_int32(f(0).filter(|x| !x.is_nan())?)),
            MathOp::MulInt32 => {
                let p = i64::from(i32_(0)?) * i64::from(i32_(1)?);
                int32((p as f64) as i64 as i32)
            }
            MathOp::AddInt32 => {
                let x = f(1).filter(|x| !x.is_nan())?;
                int32(to_int32(f64::from(i32_(0)?) + x))
            }
            MathOp::Clz32 => int32(i32_(0)?.leading_zeros() as i32),
            MathOp::Clz64 => Some(u64::from(u(0)?.leading_zeros())),
            MathOp::Ctz64 => Some(u64::from(u(0)?.trailing_zeros())),
            MathOp::Popcount64 => Some(u64::from(u(0)?.count_ones())),
            // A bit cast: the same 32 bits, unless they are a NaN's (as `F64Bits`).
            MathOp::F32Bits | MathOp::BitsF32 => {
                u(0).filter(|&b| !f32::from_bits(b as u32).is_nan() && b >> 32 == 0)
            }
            // The f16/bf16 conversions: a NaN in or out is not folded (as for doubles).
            MathOp::F16ToF32 | MathOp::Bf16ToF32 => {
                let b = u(0).filter(|&b| b >> 16 == 0)? as u16;
                let r = if self == MathOp::F16ToF32 {
                    half::f16_to_f32(b)
                } else {
                    half::bf16_to_f32(b)
                };
                (!f32::from_bits(r).is_nan()).then_some(u64::from(r))
            }
            MathOp::F32ToF16 | MathOp::F32ToBf16 => {
                let b = u(0).filter(|&b| b >> 32 == 0)? as u32;
                (!f32::from_bits(b).is_nan()).then_some(u64::from(if self == MathOp::F32ToF16 {
                    half::f32_to_f16(b)
                } else {
                    half::f32_to_bf16(b)
                }))
            }
            MathOp::F64ToF16 | MathOp::F64ToBf16 => {
                let b = u(0).filter(|&b| !f64::from_bits(b).is_nan())?;
                Some(u64::from(if self == MathOp::F64ToF16 {
                    half::f64_to_f16(b)
                } else {
                    half::f64_to_bf16(b)
                }))
            }
            // The f64 operation rounded once, which is what these are defined as; a NaN is not
            // folded.
            MathOp::SqrtF32
            | MathOp::FloorF32
            | MathOp::CeilF32
            | MathOp::TruncF32
            | MathOp::RoundF32
            | MathOp::AbsF32
            | MathOp::SignF32 => {
                let x = f64::from(f32::from_bits(u(0).filter(|&b| b >> 32 == 0)? as u32));
                let r = match self {
                    MathOp::SqrtF32 => x.sqrt(),
                    MathOp::FloorF32 => x.floor(),
                    MathOp::CeilF32 => x.ceil(),
                    MathOp::TruncF32 => x.trunc(),
                    MathOp::AbsF32 => x.abs(),
                    MathOp::SignF32 if x == 0.0 => x,
                    MathOp::SignF32 => x.signum(),
                    _ => js_round(x),
                };
                (!r.is_nan()).then_some(u64::from((r as f32).to_bits()))
            }
            MathOp::MinF32 | MathOp::MaxF32 => {
                let g = |i: usize| {
                    let x = f32::from_bits(u(i).filter(|&b| b >> 32 == 0)? as u32);
                    (!x.is_nan()).then_some(x)
                };
                let (a, b) = (g(0)?, g(1)?);
                let min = self == MathOp::MinF32;
                // Equal values are the same bits, but for the zeros: `-0` is below `0`.
                let first = if a == b {
                    a.is_sign_negative() == min
                } else {
                    (a < b) == min
                };
                Some(u64::from(if first { a } else { b }.to_bits()))
            }
            // Rust's `mul_add` rounds once, as IEEE 754 says; a NaN is not folded.
            MathOp::FmaF64 => {
                let (a, b, c) = (f(0)?, f(1)?, f(2)?);
                if a.is_nan() || b.is_nan() || c.is_nan() {
                    return None;
                }
                double(a.mul_add(b, c))
            }
            MathOp::I64ToBf16 => Some(u64::from(half::i64_to_bf16(u(0)? as i64))),
            MathOp::U64ToBf16 => Some(u64::from(half::u64_to_bf16(u(0)?))),
            // The value of an `f16`/`bf16` is its bits: these name the reinterpretation.
            MathOp::F16Bits | MathOp::BitsF16 | MathOp::Bf16Bits | MathOp::BitsBf16 => {
                u(0).filter(|&b| b >> 16 == 0)
            }
        }
    }
}

/// JS's `Math.round`: ties toward +Infinity, `-0` for `[-0.5, -0]`.
fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    if r == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        r
    }
}

/// JS's ToInt32.
fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    if x.abs() < 9_223_372_036_854_775_808.0 {
        return x as i64 as i32;
    }
    let bits = x.to_bits();
    let shift = ((bits >> 52) & 0x7ff) as i64 - 1075;
    let mantissa = (bits & ((1 << 52) - 1)) | (1 << 52);
    let low = if shift >= 32 {
        0
    } else {
        (mantissa << shift) as u32
    };
    let low = if x < 0.0 { low.wrapping_neg() } else { low };
    low as i32
}

/// How `Math.floor`, `ceil`, `trunc` and `round` round a double to a whole one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rounding {
    /// Toward -Infinity.
    Floor,
    /// Toward +Infinity.
    Ceil,
    /// Toward 0.
    Trunc,
    /// To the nearest, ties toward +Infinity (JS's `Math.round`).
    Round,
}

/// What a runtime function may do to memory, beyond its arguments and result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effects {
    /// Anything (every runtime function not listed in [`effects`]).
    Any,
    /// Reads memory, writes none (string comparison, hashing).
    ReadOnly,
    /// Reads memory and writes only state of its own that compiled code never reads: the
    /// per-thread cache of the last position translations and a string's breadcrumb table, built
    /// on first use (`charCodeAt` on non-ASCII text in the object of positions.velt, #2816:
    /// [`CHAR_CODE_AT_ENTRY`]).
    ReadCaching,
    /// Touches no memory: every [`MathOp`].
    None,
}

impl Effects {
    /// Whether the function writes no memory compiled code reads (so values loaded before a
    /// call are still valid after it, and it frees nothing).
    pub fn writes_nothing_visible(self) -> bool {
        matches!(
            self,
            Effects::None | Effects::ReadOnly | Effects::ReadCaching
        )
    }
}

/// The entry point of `charCodeAt`'s translation in the object of std/lang/string/positions.velt
/// (velt_common `prebuilt::symbol` of the `string_char_code_at` hook), which a program that links
/// the object calls in place of std's `charCodeAtWide`: [`Effects::ReadCaching`], as that
/// function's code is.
pub const CHAR_CODE_AT_ENTRY: &str = "velt_hook_string_char_code_at";

/// The entry point of the order of strings in the object of std/lang/hooks/str_order.velt (the
/// `str_compare` hook), which a program that links the object calls in place of std's
/// `strCompare` ([`STR_COMPARE`]): [`Effects::ReadOnly`], as that function's code is.
pub const STR_COMPARE_ENTRY: &str = "velt_hook_str_compare";

/// The entry point of `charCodeAt` stepping from a unit it read before (the
/// `string_char_code_at_from` hook, which velt_opt's `char_cursor` calls in loops in place of
/// [`CHAR_CODE_AT_ENTRY`]): [`Effects::ReadCaching`], as [`CHAR_CODE_AT_ENTRY`].
pub const CHAR_CODE_AT_FROM_ENTRY: &str = "velt_hook_string_char_code_at_from";

/// The entry points, in their objects, of std's searches of a string that a program calls past its
/// own short paths (velt/lang/string's two_way.velt and half_pos.velt): [`Effects::ReadOnly`], as
/// those functions' code is, so that `lines[k].indexOf(x)` still borrows the element.
pub const STRING_SEARCH_ENTRIES: [&str; 4] = [
    "velt_hook_string_two_way",
    "velt_hook_string_two_way_last",
    "velt_hook_string_half_find",
    "velt_hook_string_units_after",
];

/// std's `==` on strings (std/lang/hooks/str_key.velt, the `str_equals` hook), by its qualified
/// name ([`crate::mangle::mangle`] gives its symbol): a function that only reads, which the
/// optimizer and the LLVM backend know by name.
pub const STR_EQUALS: &str = velt_common::std_hook!(str_equals);

/// std's hash of a string key (the same file, the `str_hash` hook), as [`STR_EQUALS`].
pub const STR_HASH: &str = velt_common::std_hook!(str_hash);

/// std's order of strings (std/lang/hooks/str_order.velt, the `str_compare` hook), as
/// [`STR_EQUALS`].
pub const STR_COMPARE: &str = velt_common::std_hook!(str_compare);

/// What the runtime function `symbol` may do to memory.
pub fn effects(symbol: &str) -> Effects {
    if MathOp::of_symbol(symbol).is_some() {
        return Effects::None;
    }
    if symbol == CHAR_CODE_AT_ENTRY || symbol == CHAR_CODE_AT_FROM_ENTRY {
        return Effects::ReadCaching;
    }
    if symbol == STR_COMPARE_ENTRY || STRING_SEARCH_ENTRIES.contains(&symbol) {
        return Effects::ReadOnly;
    }
    // The SIMD operations (`velt_simd_*`, std/simd), which backends expand inline: lane
    // arithmetic, comparisons, conversions and loads read at most memory; the stores write, and
    // `velt_simd_cpuid` and `velt_simd_xgetbv` are left as unknown.
    if let Some(op) = symbol.strip_prefix("velt_simd_") {
        // A 256-bit operation writes its result through a pointer (`crate::simd::wide`).
        if let Some(crate::simd::SimdCall::Wide(..)) = crate::simd::SimdCall::of_symbol(symbol) {
            return Effects::Any;
        }
        let writes = op.ends_with("_store")
            || op.ends_with("_store_partial")
            || op == "cpuid"
            || op == "xgetbv";
        return if writes {
            Effects::Any
        } else {
            Effects::ReadOnly
        };
    }
    Effects::Any
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every operation's symbol names it and no other.
    #[test]
    fn symbols_round_trip() {
        for op in MathOp::ALL {
            assert_eq!(MathOp::of_symbol(op.symbol()), Some(op));
        }
        assert_eq!(MathOp::of_symbol("velt_math_sin"), None);
    }

    /// An extern is its operation only with the operation's signature.
    #[test]
    fn of_extern_checks_the_signature() {
        let ext = |params: Vec<Ty>, ret| ExternFn {
            symbol: "velt_math_clz64".into(),
            params,
            ret,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        assert_eq!(
            MathOp::of_extern(&ext(vec![Ty::U64], Ty::U64)),
            Some(MathOp::Clz64)
        );
        assert_eq!(MathOp::of_extern(&ext(vec![Ty::I64], Ty::U64)), None);
        assert_eq!(MathOp::of_extern(&ext(vec![Ty::U64], Ty::U32)), None);
    }

    /// An operation's name drops the symbol's prefix.
    #[test]
    fn names() {
        assert_eq!(MathOp::ToInt32.name(), "to_int32");
        assert_eq!(MathOp::F32Bits.name(), "f32_bits");
        assert_eq!(MathOp::BitsF64.name(), "bits_f64");
    }

    /// The f32 bit casts fold to the same 32 bits, except a NaN's (whose bits the hardware may
    /// change) and an argument wider than 32 bits (no valid operand is).
    #[test]
    fn f32_bit_casts_fold() {
        for x in [
            0.0f32,
            -0.0,
            1.0,
            -1.5,
            0.1,
            f32::MIN_POSITIVE,
            1e-45,
            f32::MAX,
            f32::INFINITY,
        ] {
            let b = u64::from(x.to_bits());
            assert_eq!(MathOp::F32Bits.eval(&[b]), Some(b), "{x}");
            assert_eq!(MathOp::BitsF32.eval(&[b]), Some(b), "{x}");
        }
        for nan in [0x7fc0_0000u64, 0x7f80_0001, 0xffff_ffff] {
            assert_eq!(MathOp::F32Bits.eval(&[nan]), None);
            assert_eq!(MathOp::BitsF32.eval(&[nan]), None);
        }
        assert_eq!(MathOp::BitsF32.eval(&[1 << 32]), None);
        assert_eq!(MathOp::F32Bits.eval(&[]), None);
    }

    /// The f32 square root folds correctly rounded, keeps -0, and leaves a NaN (an argument
    /// or the result of a negative one) unfolded.
    #[test]
    fn f32_sqrt_folds() {
        let f = |x: f32| u64::from(x.to_bits());
        let op = MathOp::SqrtF32;
        assert_eq!(op.eval(&[f(16.0)]), Some(f(4.0)));
        assert_eq!(op.eval(&[f(2.0)]), Some(f(std::f32::consts::SQRT_2)));
        assert_eq!(op.eval(&[f(-0.0)]), Some(f(-0.0)));
        assert_eq!(op.eval(&[f(f32::INFINITY)]), Some(f(f32::INFINITY)));
        assert_eq!(op.eval(&[f(1e-45)]), Some(f(1e-45f32.sqrt())));
        assert_eq!(op.eval(&[f(-1.0)]), None);
        assert_eq!(op.eval(&[f(f32::NAN)]), None);
        assert_eq!(op.eval(&[1 << 32]), None);
    }

    #[test]
    fn effects_of_runtime_functions() {
        for op in MathOp::ALL {
            assert_eq!(effects(op.symbol()), Effects::None, "{op:?}");
        }
        assert_eq!(effects("velt_simd_u8x16_eq"), Effects::ReadOnly);
        assert_eq!(effects("velt_simd_u8x16_load"), Effects::ReadOnly);
        assert_eq!(effects("velt_simd_u8x16_store"), Effects::Any);
        assert_eq!(effects("velt_simd_f32x4_store_partial"), Effects::Any);
        assert_eq!(effects("velt_simd_cpuid"), Effects::Any);
        assert_eq!(effects("velt_simd_f32x8_mul_add"), Effects::Any);
        assert_eq!(effects("velt_simd_f32x8_load"), Effects::Any);
        assert_eq!(effects("velt_test_write_str"), Effects::Any);
        for entry in STRING_SEARCH_ENTRIES {
            let name = entry.strip_prefix(velt_common::std_hooks::prebuilt::PREFIX);
            let hook = (velt_common::std_hooks::HOOKS.iter()).find(|h| Some(h.name) == name);
            assert!(hook.is_some_and(|h| h.prebuilt), "{entry}");
            assert_eq!(effects(entry), Effects::ReadOnly);
        }
        assert!(!Effects::Any.writes_nothing_visible());
        assert!(Effects::ReadOnly.writes_nothing_visible());
        assert!(Effects::ReadCaching.writes_nothing_visible());
        assert_eq!(effects(CHAR_CODE_AT_ENTRY), Effects::ReadCaching);
        assert_eq!(effects(CHAR_CODE_AT_FROM_ENTRY), Effects::ReadCaching);
        assert_eq!(effects(STR_COMPARE_ENTRY), Effects::ReadOnly);
        for (name, entry) in [
            ("string_char_code_at", CHAR_CODE_AT_ENTRY),
            ("string_char_code_at_from", CHAR_CODE_AT_FROM_ENTRY),
            ("str_compare", STR_COMPARE_ENTRY),
        ] {
            let hook = (velt_common::std_hooks::HOOKS.iter())
                .find(|h| h.name == name)
                .expect("the hook");
            assert_eq!(velt_common::std_hooks::prebuilt::symbol(hook), entry);
        }
    }
}
