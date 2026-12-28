//! What the backend knows about runtime functions (rt_abi.md / rt_abi_async.md), beyond their
//! signatures:
//! - the math operations (`velt_vir::math`, no runtime functions) whose semantics are exactly an
//!   LLVM intrinsic are emitted as that intrinsic; `Math.round`, and on x86-64
//!   `Math.floor`/`ceil`/`trunc`, are inline code (`rounding.rs`);
//! - JS's ToInt32, `Math.clz32` and `Math.umulh` are emitted through small `alwaysinline`
//!   helpers defined in the module (`inline_helper`): a guarded conversion with an out-of-line
//!   bit-level cold path, one `ctlz`, and the high half of a 128-bit multiply;
//! - pure or read-only functions get `memory(none)` / `memory(read)`, so values stay in
//!   registers across them and loop-invariant code moves past them;
//! - the allocator functions carry LLVM allocator attributes (`Allocator`), like rustc's
//!   `__rust_alloc` family.

use velt_vir::math::MathOp;
use velt_vir::vir::Ty;

/// LLVM intrinsic computing exactly what the math operation `op` of type `(f64) -> f64`
/// computes, where `rounding::helper` has no inline code for it. `Math.round` is not here: JS
/// rounds ties toward +Infinity, unlike `llvm.round`.
pub(crate) fn math_intrinsic(op: MathOp) -> Option<&'static str> {
    Some(match op {
        MathOp::Sqrt => "llvm.sqrt.f64",
        MathOp::Floor => "llvm.floor.f64",
        MathOp::Ceil => "llvm.ceil.f64",
        MathOp::Trunc => "llvm.trunc.f64",
        MathOp::Abs => "llvm.fabs.f64",
        _ => return None,
    })
}

/// JS ToInt32 (`velt_math_to_int32`): for |x| < 2^63 one `fptosi` to `i64` and a truncation,
/// which is exact (ToInt32 is the value modulo 2^32). NaN, ±Infinity and larger values take the
/// cold path ([`TO_INT32_SLOW`]). The guard compares the double itself, so a value converted from
/// a 32-bit integer folds to that integer.
const TO_INT32: &str = "define internal i32 @velt.to_int32(double %x) alwaysinline nounwind {
  %lo = fcmp oge double %x, 0xC3E0000000000000
  %hi = fcmp olt double %x, 0x43E0000000000000
  %in = and i1 %lo, %hi
  br i1 %in, label %fast, label %slow, !prof !{!\"branch_weights\", i32 2000, i32 1}
fast:
  %t = fptosi double %x to i64
  %r = trunc i64 %t to i32
  ret i32 %r
slow:
  %s = call i32 @velt.to_int32.slow(double %x)
  ret i32 %s
}";

/// ToInt32's cold path, which reads the low 32 bits off the double's bits: |x| ≥ 2^63 is the
/// 53-bit mantissa shifted left by `exponent - 1075` ≥ 11, whose low 32 bits are 0 from a shift of
/// 32 on, which also covers NaN and ±Infinity (exponent 2047); negated for a negative `x`. Out of
/// line (`cold noinline`): inline, arm64's early if-conversion turns the branch into selects
/// whatever its weights say, and every conversion in a loop computes this path too (#4195:
/// `bench/module_let.velt`, 21 instructions a turn instead of 12).
const TO_INT32_SLOW: &str =
    "define internal i32 @velt.to_int32.slow(double %x) cold noinline nounwind willreturn \
memory(none) {
  %b = bitcast double %x to i64
  %e = lshr i64 %b, 52
  %ex = and i64 %e, 2047
  %sh = sub i64 %ex, 1075
  %f = and i64 %b, 4503599627370495
  %m = or i64 %f, 4503599627370496
  %sh5 = and i64 %sh, 31
  %v = shl i64 %m, %sh5
  %v32 = trunc i64 %v to i32
  %gone = icmp sge i64 %sh, 32
  %low = select i1 %gone, i32 0, i32 %v32
  %neg = sub i32 0, %low
  %minus = icmp slt i64 %b, 0
  %s = select i1 %minus, i32 %neg, i32 %low
  ret i32 %s
}";

/// JS `(a * b) | 0` on int32 numbers (`velt_math_mul_int32`): the exact `i64` product; within
/// 2^53 its low 32 bits, past it converted to a double and back first, which rounds it exactly
/// like the double multiply (|p| < 2^62, so the conversions are in range).
const MUL_INT32: &str =
    "define internal i32 @velt.mul_int32(i32 %a, i32 %b) alwaysinline nounwind {
  %x = sext i32 %a to i64
  %y = sext i32 %b to i64
  %p = mul nsw i64 %x, %y
  %q = add i64 %p, 9007199254740992
  %small = icmp ule i64 %q, 18014398509481984
  br i1 %small, label %exact, label %round
exact:
  %r = trunc i64 %p to i32
  ret i32 %r
round:
  %d = sitofp i64 %p to double
  %t = fptosi double %d to i64
  %r2 = trunc i64 %t to i32
  ret i32 %r2
}";

/// JS `(a + x) | 0` for an int32 `a` and a double `x` (`velt_math_add_int32`): when `x` is a
/// whole number of at most 2^52 the double sum is exact, so it is the 32-bit sum of `a` and `x`'s
/// low bits; otherwise the doubles are added and converted (`@velt.to_int32`).
const ADD_INT32: &str =
    "define internal i32 @velt.add_int32(i32 %a, double %x) alwaysinline nounwind {
  %ax = call double @llvm.fabs.f64(double %x)
  %in = fcmp ole double %ax, 0x4330000000000000
  br i1 %in, label %conv, label %slow, !prof !{!\"branch_weights\", i32 2000, i32 1}
conv:
  %t = fptosi double %x to i64
  %back = sitofp i64 %t to double
  %whole = fcmp oeq double %back, %x
  br i1 %whole, label %int, label %slow, !prof !{!\"branch_weights\", i32 2000, i32 1}
int:
  %t32 = trunc i64 %t to i32
  %r = add i32 %a, %t32
  ret i32 %r
slow:
  %af = sitofp i32 %a to double
  %s = fadd double %af, %x
  %r2 = call i32 @velt.to_int32(double %s)
  ret i32 %r2
}";

/// The declaration `math_intrinsic` also emits for `Math.abs` (one line, so the two coincide).
const FABS: &str = "declare double @llvm.fabs.f64(double)";

/// `x.leadingZeros()` / `trailingZeros()` / `countOnes()` on 64 bits (`velt_math_clz64`,
/// `_ctz64`, `_popcount64`): `ctlz`, `cttz` (both defined for 0: 64) and `ctpop`.
const CLZ64_DECL: &str = "declare i64 @llvm.ctlz.i64(i64, i1)";
const CLZ64: &str = "define internal i64 @velt.clz64(i64 %x) alwaysinline nounwind {
  %r = call i64 @llvm.ctlz.i64(i64 %x, i1 false)
  ret i64 %r
}";
/// One line each, so that they coincide with the same declarations elsewhere (`mask.first()`).
const CTZ64_DECL: &str = "declare i64 @llvm.cttz.i64(i64, i1)";
const CTZ64: &str = "define internal i64 @velt.ctz64(i64 %x) alwaysinline nounwind {
  %r = call i64 @llvm.cttz.i64(i64 %x, i1 false)
  ret i64 %r
}";
const POPCOUNT64_DECL: &str = "declare i64 @llvm.ctpop.i64(i64)";
const POPCOUNT64: &str = "define internal i64 @velt.popcount64(i64 %x) alwaysinline nounwind {
  %r = call i64 @llvm.ctpop.i64(i64 %x)
  ret i64 %r
}";

/// `Math.clz32` (`velt_math_clz32`): `ctlz`, defined for 0 (32).
const CLZ32: &str = "declare i32 @llvm.ctlz.i32(i32, i1)
define internal i32 @velt.clz32(i32 %x) alwaysinline nounwind {
  %r = call i32 @llvm.ctlz.i32(i32 %x, i1 false)
  ret i32 %r
}";

/// `Math.umulh` (`velt_math_umulh`): the high 64 bits of the unsigned 128-bit product, which
/// is one multiply instruction on x86-64 and AArch64.
const UMULH: &str = "define internal i64 @velt.umulh(i64 %a, i64 %b) alwaysinline nounwind {
  %x = zext i64 %a to i128
  %y = zext i64 %b to i128
  %p = mul nuw i128 %x, %y
  %h = lshr i128 %p, 64
  %r = trunc i128 %h to i64
  ret i64 %r
}";

/// `x.toBits()` / `f64.fromBits(b)` (`velt_math_f64_bits`, `_bits_f64`): one bitcast.
const F64_BITS: &str = "define internal i64 @velt.f64_bits(double %x) alwaysinline nounwind {
  %r = bitcast double %x to i64
  ret i64 %r
}";
const BITS_F64: &str = "define internal double @velt.bits_f64(i64 %b) alwaysinline nounwind {
  %r = bitcast i64 %b to double
  ret double %r
}";
/// `x.toBits()` / `f32.fromBits(b)` (`velt_math_f32_bits`, `_bits_f32`): one bitcast.
const F32_BITS: &str = "define internal i32 @velt.f32_bits(float %x) alwaysinline nounwind {
  %r = bitcast float %x to i32
  ret i32 %r
}";
const BITS_F32: &str = "define internal float @velt.bits_f32(i32 %b) alwaysinline nounwind {
  %r = bitcast i32 %b to float
  ret float %r
}";

/// The f32 square root (`velt_math_sqrt_f32`): `llvm.sqrt.f32`, one `fsqrt s` / `sqrtss`.
const SQRT_F32_DECL: &str = "declare float @llvm.sqrt.f32(float)";
const SQRT_F32: &str = "define internal float @velt.sqrt_f32(float %x) alwaysinline nounwind {
  %r = call float @llvm.sqrt.f32(float %x)
  ret float %r
}";

/// `Math.abs` of an `f32` (`velt_math_fabs_f32`): one `andps` / `fabs s`.
const FABS_F32_DECL: &str = "declare float @llvm.fabs.f32(float)";
const FABS_F32: &str = "define internal float @velt.fabs_f32(float %x) alwaysinline nounwind {
  %r = call float @llvm.fabs.f32(float %x)
  ret float %r
}";

/// `Math.sign` of an `f32` (`velt_math_sign_f32`), without branches, so that a loop of it
/// vectorizes: `-0` and NaN, which compare with 0 as neither, stay.
const SIGN_F32: &str = "define internal float @velt.sign_f32(float %x) alwaysinline nounwind {
  %below = fcmp olt float %x, 0.0
  %rest = select i1 %below, float -1.0, float %x
  %above = fcmp ogt float %x, 0.0
  %r = select i1 %above, float 1.0, float %rest
  ret float %r
}";

/// `Math.min` and `Math.max` of two `f32`s (`velt_math_min_f32`, `_max_f32`): the smaller (or
/// larger) by an ordered comparison; of equal values the bits combined, so that `-0` is below `0`;
/// where either is NaN their sum, a NaN. What `llvm.minimum` computes, for which x86-64 has no
/// instruction (`simd::min_max` does the same on vectors).
const MIN_F32: &str =
    "define internal float @velt.min_f32(float %x, float %y) alwaysinline nounwind {
  %xi = bitcast float %x to i32
  %yi = bitcast float %y to i32
  %less = fcmp olt float %x, %y
  %picked = select i1 %less, float %x, float %y
  %bits = or i32 %xi, %yi
  %zeros = bitcast i32 %bits to float
  %equal = fcmp oeq float %x, %y
  %ordered = select i1 %equal, float %zeros, float %picked
  %nan = fcmp uno float %x, %y
  %sum = fadd float %x, %y
  %r = select i1 %nan, float %sum, float %ordered
  ret float %r
}";
const MAX_F32: &str =
    "define internal float @velt.max_f32(float %x, float %y) alwaysinline nounwind {
  %xi = bitcast float %x to i32
  %yi = bitcast float %y to i32
  %more = fcmp ogt float %x, %y
  %picked = select i1 %more, float %x, float %y
  %bits = and i32 %xi, %yi
  %zeros = bitcast i32 %bits to float
  %equal = fcmp oeq float %x, %y
  %ordered = select i1 %equal, float %zeros, float %picked
  %nan = fcmp uno float %x, %y
  %sum = fadd float %x, %y
  %r = select i1 %nan, float %sum, float %ordered
  ret float %r
}";
/// The same where they are one instruction (`fmin s` and `fmax s` on arm64, `f32.min` and
/// `f32.max` on WebAssembly).
const MIN_F32_DECL: &str = "declare float @llvm.minimum.f32(float, float)";
const MIN_F32_ONE: &str =
    "define internal float @velt.min_f32(float %x, float %y) alwaysinline nounwind {
  %r = call float @llvm.minimum.f32(float %x, float %y)
  ret float %r
}";
const MAX_F32_DECL: &str = "declare float @llvm.maximum.f32(float, float)";
const MAX_F32_ONE: &str =
    "define internal float @velt.max_f32(float %x, float %y) alwaysinline nounwind {
  %r = call float @llvm.maximum.f32(float %x, float %y)
  ret float %r
}";

/// The helper of the `f32` minimum or maximum `op`: LLVM's intrinsic where the target has the
/// instruction (`one`), else the comparisons (x86-64).
pub(crate) fn min_max_f32(op: MathOp, one: bool) -> Option<InlineHelper> {
    Some(match (op, one) {
        (MathOp::MinF32, true) => ("@velt.min_f32", &[MIN_F32_DECL, MIN_F32_ONE]),
        (MathOp::MinF32, false) => ("@velt.min_f32", &[MIN_F32]),
        (MathOp::MaxF32, true) => ("@velt.max_f32", &[MAX_F32_DECL, MAX_F32_ONE]),
        (MathOp::MaxF32, false) => ("@velt.max_f32", &[MAX_F32]),
        _ => return None,
    })
}

/// `a * b + c` rounded once (`velt_math_fma_f64`): `llvm.fma.f64`, one `fmadd` / `vfmadd` where
/// the target has FMA, else C's `fma`.
const FMA_F64_DECL: &str = "declare double @llvm.fma.f64(double, double, double)";
const FMA_F64: &str = "define internal double @velt.fma_f64(double %a, double %b, double %c) \
alwaysinline nounwind {
  %r = call double @llvm.fma.f64(double %a, double %b, double %c)
  ret double %r
}";

/// A math operation the backend emits as a call of a helper defined in the module:
/// the helper's name and its definition (with what it declares). The helper has the
/// operation's signature (`MathOp::signature`).
pub(crate) fn inline_helper(op: MathOp) -> Option<InlineHelper> {
    Some(match op {
        MathOp::ToInt32 => ("@velt.to_int32", &[TO_INT32_SLOW, TO_INT32]),
        MathOp::MulInt32 => ("@velt.mul_int32", &[MUL_INT32]),
        MathOp::AddInt32 => (
            "@velt.add_int32",
            &[FABS, ADD_INT32, TO_INT32_SLOW, TO_INT32],
        ),
        MathOp::Clz32 => ("@velt.clz32", &[CLZ32]),
        MathOp::Clz64 => ("@velt.clz64", &[CLZ64_DECL, CLZ64]),
        MathOp::Ctz64 => ("@velt.ctz64", &[CTZ64_DECL, CTZ64]),
        MathOp::Popcount64 => ("@velt.popcount64", &[POPCOUNT64_DECL, POPCOUNT64]),
        MathOp::Umulh => ("@velt.umulh", &[UMULH]),
        MathOp::F64Bits => ("@velt.f64_bits", &[F64_BITS]),
        MathOp::BitsF64 => ("@velt.bits_f64", &[BITS_F64]),
        MathOp::F32Bits => ("@velt.f32_bits", &[F32_BITS]),
        MathOp::BitsF32 => ("@velt.bits_f32", &[BITS_F32]),
        MathOp::SqrtF32 => ("@velt.sqrt_f32", &[SQRT_F32_DECL, SQRT_F32]),
        MathOp::AbsF32 => ("@velt.fabs_f32", &[FABS_F32_DECL, FABS_F32]),
        MathOp::SignF32 => ("@velt.sign_f32", &[SIGN_F32]),
        MathOp::FmaF64 => ("@velt.fma_f64", &[FMA_F64_DECL, FMA_F64]),
        _ => return None,
    })
}

/// A helper's name and its definitions (with what they declare).
pub(crate) type InlineHelper = (&'static str, &'static [&'static str]);

/// How much memory a runtime function may touch: `velt_vir::math` holds the one list, which
/// `velt_opt` reads too.
pub(crate) use velt_vir::math::{effects, Effects};

/// A function of the runtime allocator (rt_abi.md "Memory"), declared the way rustc declares
/// `__rust_alloc` / `__rust_realloc` / `__rust_dealloc`: LLVM then knows the result is a fresh
/// block of `size` bytes aligned to `align` that nothing else points to, that the calls touch
/// no program memory except the block they are given (so values loaded before a `push` that
/// grows an array stay in registers across it), and that an alloc/free pair of the same family
/// whose block is never used can be deleted. std's heap hooks uphold this: they only call
/// mimalloc (wasi-libc's `malloc` on WebAssembly) and stop the program on failure. So do velt_opt's wrappers
/// of std's hooks (`velt.heap.alloc`, `velt.heap.realloc`: std/lang/hooks/heap.velt), which a
/// release build calls in their place for an allocation of a run-time size and for growth: their
/// definitions get the same attributes, but for the alloc wrapper's `allockind` and family (below),
/// and they stay out of line (`noinline`), so a loop that grows an array sees the same call as with
/// the runtime's functions.
///
/// mimalloc's own functions, which a release build's generated code calls through std's hooks
/// (std/lang/hooks/heap.velt, #2196), get the same attributes, `allockind` included, so an
/// object whose block never escapes is not allocated at all (#4104), as with the runtime's
/// functions. LLVM then deletes the hook's null check with the call it removes. That is only
/// right for a request that can't fail: one larger than memory must stop the program whether or
/// not its block is used (tests/golden/lang/array_alloc_past_memory.velt). So a size that can
/// fail goes through a call LLVM can't delete:
/// - A run-time size goes through the alloc wrapper, which is no allocator to LLVM: the
///   `noalias` result, `allocsize` and the memory effects, but no `allockind` and no family, so
///   its call stays even when nothing frees the block (the program exits first:
///   tests/golden/lang/array_alloc_runtime_exit_past_memory.velt). mimalloc's functions are of
///   another family (`"mimalloc"`) than the realloc wrapper's, so a block it grew, freed by
///   `mi_free`, is not a pair to delete either.
/// - `heapAlloc` sends a constant size above its bound to a function of its own, out of line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Allocator {
    /// `velt_heap_alloc(size: u64, align: u64) -> ptr`
    Alloc,
    /// `velt_heap_realloc(p: ptr, old_size: u64, align: u64, new_size: u64) -> ptr`
    Realloc,
    /// `velt_heap_free(p: ptr, size: u64, align: u64)`
    Free,
    /// velt_opt's `velt.heap.alloc(size: u64, align: u64) -> ptr`: not an allocator to LLVM
    /// (the type's docs).
    AllocWrapper,
    /// `mi_malloc(size) -> ptr`
    MiMalloc,
    /// `mi_malloc_aligned(size, alignment) -> ptr`
    MiMallocAligned,
    /// `mi_zalloc(size) -> ptr`: zeroed (std's `heapAllocZeroed`, `arrayZeroed`)
    MiZalloc,
    /// `mi_zalloc_aligned(size, alignment) -> ptr`
    MiZallocAligned,
    /// `mi_realloc(p, newsize) -> ptr`
    MiRealloc,
    /// `mi_realloc_aligned(p, newsize, alignment) -> ptr`
    MiReallocAligned,
    /// `mi_free(p)`
    MiFree,
}

/// `"alloc-family"` of the runtime's three functions and velt_opt's wrappers (a block is freed
/// by the same family).
const ALLOC_FAMILY: &str = "\"alloc-family\"=\"velt_heap_alloc\"";

/// `"alloc-family"` of mimalloc's functions: another family than the wrappers', so that a block
/// of a run-time size, which the wrapper allocates and `mi_free` frees, is never a pair LLVM can
/// delete (the type's docs).
const MI_FAMILY: &str = "\"alloc-family\"=\"mimalloc\"";

impl Allocator {
    /// The allocator role of `symbol`, if the extern has the expected signature.
    pub(crate) fn of(symbol: &str, params: &[Ty], ret: Ty) -> Option<Allocator> {
        use Ty::{Ptr, Unit, U64};
        let (kind, want_params, want_ret): (_, &[Ty], _) = match symbol {
            // velt_opt's wrappers of std's hooks are these functions where a release build
            // allocates through mimalloc (velt_opt's heap_calls), with the same contract.
            "velt_heap_alloc" => (Allocator::Alloc, &[U64, U64], Ptr),
            velt_vir::heap::ALLOC_WRAPPER => (Allocator::AllocWrapper, &[U64, U64], Ptr),
            "velt_heap_realloc" | velt_vir::heap::REALLOC_WRAPPER => {
                (Allocator::Realloc, &[Ptr, U64, U64, U64], Ptr)
            }
            "velt_heap_free" => (Allocator::Free, &[Ptr, U64, U64], Unit),
            "mi_malloc" => (Allocator::MiMalloc, &[U64], Ptr),
            "mi_malloc_aligned" => (Allocator::MiMallocAligned, &[U64, U64], Ptr),
            "mi_zalloc" => (Allocator::MiZalloc, &[U64], Ptr),
            "mi_zalloc_aligned" => (Allocator::MiZallocAligned, &[U64, U64], Ptr),
            "mi_realloc" => (Allocator::MiRealloc, &[Ptr, U64], Ptr),
            "mi_realloc_aligned" => (Allocator::MiReallocAligned, &[Ptr, U64, U64], Ptr),
            "mi_free" => (Allocator::MiFree, &[Ptr], Unit),
            _ => return None,
        };
        (params == want_params && ret == want_ret).then_some(kind)
    }

    /// Attributes of the returned pointer (`noalias`: fresh memory, like `malloc`).
    pub(crate) fn return_attrs(self) -> &'static str {
        match self {
            Allocator::Alloc | Allocator::Realloc | Allocator::AllocWrapper => "noalias noundef ",
            // As clang declares `malloc`: null on failure, else a fresh block.
            Allocator::MiMalloc
            | Allocator::MiMallocAligned
            | Allocator::MiZalloc
            | Allocator::MiZallocAligned
            | Allocator::MiRealloc
            | Allocator::MiReallocAligned => "noalias ",
            Allocator::Free | Allocator::MiFree => "",
        }
    }

    /// `nocapture` (the spelling LLVM 16 accepts for `captures(none)`) lets a
    /// loop keep an array's data pointer across a free. A successful realloc
    /// returns a fresh allocation even if its address is unchanged.
    pub(crate) fn param_attrs(self, i: usize, checking_wrapper: bool) -> &'static str {
        match (self, i) {
            // The checking wrapper can quarantine the old pointer and read
            // its poison later (heap_check_state.velt, park and modified).
            (Allocator::Realloc, 0) if checking_wrapper => " noundef allocptr",
            (Allocator::Realloc | Allocator::Free, 0) => " noundef allocptr nocapture",
            (Allocator::MiRealloc | Allocator::MiReallocAligned | Allocator::MiFree, 0) => {
                " allocptr nocapture"
            }
            (Allocator::Alloc, 1) | (Allocator::Realloc, 2) => " noundef allocalign",
            (Allocator::MiMallocAligned | Allocator::MiZallocAligned, 1)
            | (Allocator::MiReallocAligned, 2) => " noundef allocalign",
            _ => " noundef",
        }
    }

    /// Function attributes (the contents of its attribute group). The memory effects are the
    /// ones LLVM gives libc `malloc` / `realloc` / `free`.
    pub(crate) fn function_attrs(self) -> String {
        let (kind, rest) = match self {
            // The memory effects, without `allockind`: a call whose block nothing frees (the
            // program exits first) must not be deleted with its out-of-memory stop.
            Allocator::AllocWrapper => {
                return "nounwind allocsize(0) memory(inaccessiblemem: readwrite)".to_string()
            }
            Allocator::Alloc => (
                "alloc,uninitialized,aligned",
                "allocsize(0) memory(inaccessiblemem: readwrite)",
            ),
            Allocator::Realloc => (
                "realloc,aligned",
                "allocsize(3) memory(argmem: readwrite, inaccessiblemem: readwrite)",
            ),
            Allocator::Free => (
                "free",
                "memory(argmem: readwrite, inaccessiblemem: readwrite)",
            ),
            Allocator::MiMalloc => (
                "alloc,uninitialized",
                "allocsize(0) memory(inaccessiblemem: readwrite)",
            ),
            Allocator::MiMallocAligned => (
                "alloc,uninitialized,aligned",
                "allocsize(0) memory(inaccessiblemem: readwrite)",
            ),
            Allocator::MiZalloc => (
                "alloc,zeroed",
                "allocsize(0) memory(inaccessiblemem: readwrite)",
            ),
            Allocator::MiZallocAligned => (
                "alloc,zeroed,aligned",
                "allocsize(0) memory(inaccessiblemem: readwrite)",
            ),
            Allocator::MiRealloc => (
                "realloc",
                "allocsize(1) memory(argmem: readwrite, inaccessiblemem: readwrite)",
            ),
            Allocator::MiReallocAligned => (
                "realloc,aligned",
                "allocsize(1) memory(argmem: readwrite, inaccessiblemem: readwrite)",
            ),
            Allocator::MiFree => (
                "free",
                "memory(argmem: readwrite, inaccessiblemem: readwrite)",
            ),
        };
        let family = match self {
            Allocator::Alloc | Allocator::Realloc | Allocator::Free => ALLOC_FAMILY,
            _ => MI_FAMILY,
        };
        format!("nounwind allockind(\"{kind}\") {rest} {family}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_old_block_is_nocapture_except_in_the_checking_wrapper() {
        use Allocator::{Free, MiFree, MiRealloc, MiReallocAligned, Realloc};
        for kind in [Free, Realloc, MiFree, MiRealloc, MiReallocAligned] {
            assert!(kind.param_attrs(0, false).contains("allocptr nocapture"));
            assert!(!kind.param_attrs(1, false).contains("nocapture"));
        }
        assert_eq!(Realloc.param_attrs(0, true), " noundef allocptr");
    }

    #[test]
    fn classification() {
        assert_eq!(math_intrinsic(MathOp::Sqrt), Some("llvm.sqrt.f64"));
        assert_eq!(math_intrinsic(MathOp::Round), None);
        // Every math operation is an instruction or a helper.
        for op in MathOp::ALL {
            let inline = math_intrinsic(op).is_some()
                || inline_helper(op).is_some()
                || crate::half::helper(op, crate::half::HalfNative::None).is_some()
                || min_max_f32(op, false).is_some()
                || op.rounding().or(op.rounding_f32()).is_some();
            assert!(inline, "{op:?}");
            // No helper calls a runtime function: there are none for math (#2196).
            for def in inline_helper(op).map_or(&[][..], |(_, defs)| defs) {
                assert!(!def.contains("@velt_rt_"), "{op:?}: {def}");
            }
        }
        assert_eq!(
            Allocator::of("velt_heap_alloc", &[Ty::U64, Ty::U64], Ty::Ptr),
            Some(Allocator::Alloc)
        );
        assert_eq!(
            Allocator::of("velt_heap_free", &[Ty::Ptr, Ty::U64, Ty::U64], Ty::Unit),
            Some(Allocator::Free)
        );
        // A different signature is not the runtime allocator.
        assert_eq!(Allocator::of("velt_heap_alloc", &[Ty::U64], Ty::Ptr), None);
        // mimalloc's functions are allocators to LLVM, of the runtime's family (the type's docs).
        let mi = Allocator::of("mi_malloc", &[Ty::U64], Ty::Ptr);
        assert_eq!(mi, Some(Allocator::MiMalloc));
        let attrs = Allocator::MiMalloc.function_attrs();
        assert!(
            attrs.contains("memory(inaccessiblemem: readwrite)"),
            "{attrs}"
        );
        assert!(
            attrs.contains("allockind(\"alloc,uninitialized\")"),
            "{attrs}"
        );
        assert!(attrs.contains("allocsize(0)"), "{attrs}");
        assert!(attrs.contains(MI_FAMILY), "{attrs}");
        // Not the wrappers' family: a wrapper's block freed by `mi_free` is not a pair.
        assert!(!attrs.contains(ALLOC_FAMILY), "{attrs}");
        // The alloc wrapper keeps the memory effects, not `allockind` (the type's docs).
        let wrapper = Allocator::of(velt_vir::heap::ALLOC_WRAPPER, &[Ty::U64, Ty::U64], Ty::Ptr);
        assert_eq!(wrapper, Some(Allocator::AllocWrapper));
        let w = Allocator::AllocWrapper.function_attrs();
        assert!(w.contains("memory(inaccessiblemem: readwrite)"), "{w}");
        assert!(
            !w.contains("allockind") && !w.contains("alloc-family"),
            "{w}"
        );
        let free = Allocator::MiFree.function_attrs();
        assert!(free.contains("allockind(\"free\")"), "{free}");
        assert_eq!(
            Allocator::of("mi_free", &[Ty::Ptr], Ty::Unit),
            Some(Allocator::MiFree)
        );
        assert_eq!(Allocator::of("mi_free", &[Ty::U64], Ty::Unit), None);
    }

    #[test]
    fn mimalloc_zeroed_allocations_are_zeroed_allocators() {
        assert_eq!(
            Allocator::of("mi_zalloc", &[Ty::U64], Ty::Ptr),
            Some(Allocator::MiZalloc)
        );
        let z = Allocator::MiZalloc.function_attrs();
        assert!(z.contains("allockind(\"alloc,zeroed\")"), "{z}");
        assert!(z.contains("allocsize(0)"), "{z}");
        assert!(z.contains(MI_FAMILY), "{z}");
        assert_eq!(
            Allocator::of("mi_zalloc_aligned", &[Ty::U64, Ty::U64], Ty::Ptr),
            Some(Allocator::MiZallocAligned)
        );
        let za = Allocator::MiZallocAligned.function_attrs();
        assert!(za.contains("allockind(\"alloc,zeroed,aligned\")"), "{za}");
        assert!(za.contains(MI_FAMILY), "{za}");
        assert_eq!(
            Allocator::MiZallocAligned.param_attrs(1, false),
            " noundef allocalign"
        );
    }
}
