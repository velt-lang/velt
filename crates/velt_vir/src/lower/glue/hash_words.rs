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
//! is spread like `Map<i64, V>`. Other `number` keys hash as their bits: the multiplication's
//! top bits depend on every bit of them, and fractions in a progression (`i * 0.25`, `i / 3`,
//! `i + 0.5`), reciprocals and random ones spread as evenly as through SplitMix64's mixer
//! (mean displacement 0.08 to 0.8 at up to 262,144 keys), which cost 11 instructions per key.
//! The bits of a float compared by bits and a SIMD value's first half still pass that mixer
//! (`word_hash`).

use velt_sema::hir::{TyId, TyKind};

use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Const, Intrinsic, Operand, Place, Rvalue, Ty, UnOp};

/// SplitMix64's multiplier.
const MIX_K: u64 = 0xbf58_476d_1ce4_e5b9;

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

    /// `hash(key, whole)` of the key of type `ty` at `place`: `hash_value`'s, except for a float
    /// key of a map whose float keys all hold integers (`whole`, a Bool the closure lowers),
    /// which hashes as its truncation alone (`Map`'s `WHOLE_KEYS`, std/lang/map/layout.velt).
    /// Other keys don't lower `whole`: with it, a `Map`'s `get` and `set` of a string key read
    /// the map's `shift` between their hashes, and LLVM no longer took the two for one.
    pub(in crate::lower) fn key_hash(
        &mut self,
        place: &Place,
        ty: TyId,
        whole: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        match self.cx.kind(ty) {
            TyKind::Float(f) if !f.is_storage() && !self.bits_mode => {
                let vt = self.cx.ty(ty);
                let whole = whole(self);
                self.whole_key_hash(Operand::Copy(place.clone()), vt, whole)
            }
            _ => self.hash_value(place, ty),
        }
    }

    /// The hash of float `v` (of type `vt`) where `whole` says every float key of the map holds
    /// an integer: there the truncation alone, else `number_key_hash`. The two agree on such
    /// keys (and on `NaN`), so a map switches without rehashing (std/lang/map/table.velt). A branch,
    /// not a select: a select waits for both sides, and the round trip is the longer chain
    /// (llvm-mca, x86-64, from key to hash: 12 cycles against 20 on Skylake); a map's `whole`
    /// stays the same from lookup to lookup, which predicts it.
    fn whole_key_hash(&mut self, v: Operand, vt: Ty, whole: Operand) -> Operand {
        let out = self.temp(Ty::U64);
        let (on, off, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(whole, on, off);
        self.switch_to(on);
        let trunc = Intrinsic::TruncI64 { f32: vt == Ty::F32 };
        let i = self.rvalue_temp(Ty::I64, Rvalue::Intrinsic(trunc, vec![v.clone()]));
        self.assign(Place::local(out), Rvalue::Cast(i, Ty::U64));
        self.goto(done);
        self.switch_to(off);
        // The truncation of `v + 0`, not of `v`. Given the same instruction in both arms, LLVM
        // hoists it and folds what is left into a select (seen on x86-64). A saturating `Cast`
        // kept them apart, but cost x86-64 two compares and selects per hash, and gave `NaN` 0
        // against the whole arm's `i64::MIN`. Adding 0 changes only `-0`, to `0`, which
        // truncates the same, so both arms truncate every float alike; LLVM keeps the addition
        // (it would change the sign of `-0`).
        let zero = Operand::Const(Const::Float(0.0), vt);
        let plus = self.rvalue_temp(vt, Rvalue::Binary(BinOp::Add, v.clone(), zero));
        let i = self.rvalue_temp(Ty::I64, Rvalue::Intrinsic(trunc, vec![plus]));
        let h = self.number_key_hash_of(v, vt, i);
        self.assign(Place::local(out), Rvalue::Use(h));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }

    /// The hash of float `v` (of type `vt`) as a key: the integer it holds, if it holds one
    /// (`-0` is `0`), else its bits. Out of `i64`'s range the truncation gives a value of the
    /// target's (`Intrinsic::TruncI64`), the same for equal keys; a float it does not convert
    /// back to takes its bits. Selects, not a branch:
    /// keys that are whole and keys that are not
    /// often alternate in one map (steps of 0.5), and a mispredicted branch costs more than
    /// computing both.
    pub(in crate::lower) fn number_key_hash(&mut self, v: Operand, vt: Ty) -> Operand {
        // Not a `Cast`, which saturates: x86-64's `cvttsd2si` alone gives `i64::MIN` out of
        // range, which converts back to -2^63 and so differs from the key, which takes its bits;
        // saturating costs two compares and selects there.
        let trunc = Intrinsic::TruncI64 { f32: vt == Ty::F32 };
        let i = self.rvalue_temp(Ty::I64, Rvalue::Intrinsic(trunc, vec![v.clone()]));
        self.number_key_hash_of(v, vt, i)
    }

    /// `number_key_hash` of `v` given `i`, its truncation to I64 (any conversion that is exact
    /// for whole floats in range).
    fn number_key_hash_of(&mut self, v: Operand, vt: Ty, i: Operand) -> Operand {
        let back = self.rvalue_temp(vt, Rvalue::Cast(i.clone(), vt));
        // Whole or `NaN`: neither below nor above the value converted back. `NaN` truncates to
        // the target's one value (0, or `i64::MIN` on x86-64) and takes that: one hash for every
        // `NaN`, shared with that integer, which the key comparison tells apart. Written as one test, `!(v < back || v > back)`, LLVM's `fcmp ueq`: an
        // equality and a `NaN` test of their own each kept a compare and a select on x86-64.
        let lt = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, v.clone(), back.clone()));
        let gt = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, v.clone(), back));
        let apart = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, lt, gt));
        let takes_int = self.rvalue_temp(Ty::Bool, Rvalue::Unary(UnOp::Not, apart));
        let int = self.rvalue_temp(Ty::U64, Rvalue::Cast(i, Ty::U64));
        // The bits count only where `v` is neither whole nor `NaN`, so never for `-0`.
        let bits = self.float_bits(v, vt);
        let mask = self.bool_mask(takes_int);
        self.select(mask, int, bits)
    }
}
