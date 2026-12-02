//! The hash of a key that is one word: an integer, a float, a pointer (an object's identity).
//!
//! `Map` scrambles every hash with Fibonacci hashing (`p = h * 2^64/phi`, the home slot is
//! `p`'s top bits: std/lang/map/layout.velt). For integers that is the best a multiplication
//! can do: keys in an arithmetic progression (ids, counters, packed k-mers) land evenly spread,
//! so their probes stay short. An integer therefore hashes as itself; a multiplication in
//! front (FxHash's, as before) only replaced the golden ratio with another constant, and
//! dense keys then took 1.3 to 1.6 times as long, integer-valued `number` keys up to 4.5 times.
//!
//! A pointer (an object's identity) hashes as itself over 8: objects allocated one after
//! another advance by their size class, a small multiple of 8, and the golden ratio times a
//! small integer still spreads a progression evenly. A promise's identity is a counter. Before,
//! each passed FxHash's multiplication too, and `Map<object, V>` took up to four times as long
//! at some sizes and not at others, by that constant's luck at the stride.
//!
//! A float that holds an integer hashes as that integer, so `Map<number, V>` with integer keys
//! is spread like `Map<i64, V>`. Other floats vary in their top bits, which no progression
//! describes: they pass a shift-xor-multiply-shift-xor first (SplitMix64's mixer up to its last
//! multiplication, which `Map`'s is), as do the bits of a float compared by bits and a SIMD
//! value's first half.

use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Rvalue, Ty};

/// SplitMix64's multiplier.
const MIX_K: u64 = 0xbf58_476d_1ce4_e5b9;

/// The hash of every `NaN`: the word hash of the canonical `NaN`'s bits (any one value would do).
const NAN_HASH: u64 = mix(0x7ff8_0000_0000_0000);

/// `word_hash` of a constant.
const fn mix(x: u64) -> u64 {
    let y = (x ^ (x >> 30)).wrapping_mul(MIX_K);
    y ^ (y >> 27)
}

impl FnLower<'_, '_> {
    /// The hash of word `x` (U64) that is no integer and no pointer: `y = (x ^ x >> 30) * K`,
    /// `y ^ y >> 27`.
    pub(in crate::lower) fn word_hash(&mut self, x: Operand) -> Operand {
        let s = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::UShr, x.clone(), cint(30, Ty::U64)),
        );
        let x = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitXor, x, s));
        let y = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, x, cint(MIX_K as i128, Ty::U64)),
        );
        let s = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::UShr, y.clone(), cint(27, Ty::U64)),
        );
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitXor, y, s))
    }

    /// The hash of pointer `x` (U64): the pointer over 8, as every object is 8-aligned.
    pub(in crate::lower) fn pointer_hash(&mut self, x: Operand) -> Operand {
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, x, cint(3, Ty::U64)))
    }

    /// The hash of float `v` (of type `vt`) as a key: the integer it holds, if it holds one
    /// (`-0` is `0`), else the word hash of its key bits (every `NaN` alike). Out of `i64`'s
    /// range the conversion saturates, and the value it gives back differs, so such a float
    /// takes the bits too. Selects, not a branch: keys that are whole and keys that are not
    /// often alternate in one map (steps of 0.5), and a mispredicted branch costs more than
    /// computing both.
    pub(in crate::lower) fn number_key_hash(&mut self, v: Operand, vt: Ty) -> Operand {
        let i = self.rvalue_temp(Ty::I64, Rvalue::Cast(v.clone(), Ty::I64));
        let back = self.rvalue_temp(vt, Rvalue::Cast(i.clone(), vt));
        let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, v.clone()));
        let int = self.rvalue_temp(Ty::U64, Rvalue::Cast(i, Ty::U64));
        // The bits count only where `v` is not whole, so never for `0` or `-0`: only `NaN`
        // needs its one pattern.
        let bits = self.float_bits(v.clone(), vt);
        let mixed = self.word_hash(bits);
        let is_nan = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, v.clone(), v));
        let mask = self.bool_mask(is_nan);
        let nan = cint(NAN_HASH as i128, Ty::U64);
        let mixed = self.select(mask, nan, mixed);
        let mask = self.bool_mask(whole);
        self.select(mask, int, mixed)
    }
}
