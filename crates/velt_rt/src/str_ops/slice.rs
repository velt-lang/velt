//! Sub-strings and code units for the runtime's tests. A byte range of a string as a string is
//! std's (std/lang/string/byte_slice.velt `byteSlice`, #2196), and so are `slice`, `substring`,
//! `charAt` and `at` (std/lang/string/positions.velt, #2816), `charCodeAt` past an ASCII string,
//! `repeat`, `padStart`, `padEnd` (#2198) and `String.fromCharCode` (unit_string.velt). The tests
//! keep the runtime's own cut ([`byte_slice`]) to make the forms whose release they check.

#![cfg(test)]

use crate::str::wtf8;
use crate::str::VeltStr;

/// The `units` of [`byte_slice`] of a caller that doesn't know the piece's UTF-16 length.
pub const UNCOUNTED: u64 = u64::MAX;

/// Bytes `start..end` of `s`'s WTF-8 as a string, in the form std's `byteSlice` gives it
/// (`VeltStr::substring`): `units` is the piece's UTF-16 length, or [`UNCOUNTED`]. For the
/// runtime's tests.
///
/// # Safety
/// `s` must be valid, `start <= end <= byte length`, both at code point boundaries.
pub(crate) unsafe fn byte_slice(
    s: *const VeltStr,
    start: u64,
    end: u64,
    units: u64,
    out: *mut VeltStr,
) {
    let (start, end) = (start as usize, end as usize);
    out.write(if units == UNCOUNTED {
        (*s).substring(start, end)
    } else {
        (*s).substring_units(start, end, units as usize)
    });
}


/// `s.charCodeAt(i)` for the runtime's tests: the UTF-16 code unit at `i`
/// (the high or the low surrogate of a pair), or -1 when out of range. The method itself is std's
/// (`charCodeAtWide`, std/lang/string/positions.velt, #2816).
///
/// # Safety
/// `s` must be valid.
#[allow(
    dead_code,
    reason = "velt_rt's tests/abi call it; velt_rt_wasm compiles this file too"
)]
pub(crate) unsafe fn char_code_at(s: &VeltStr, i: i64) -> i64 {
    match usize::try_from(i) {
        Ok(i) if i < s.units() => {
            let bytes = s.as_bytes();
            if s.is_ascii() {
                return bytes[i] as i64;
            }
            let (byte, low_half) = unit_pos(s, i);
            let (cp, _) = wtf8::decode_at(bytes, byte);
            (match (cp >= 0x10000, low_half) {
                (false, _) => cp,
                (true, false) => 0xD800 + ((cp - 0x10000) >> 10),
                (true, true) => 0xDC00 + ((cp - 0x10000) & 0x3FF),
            }) as i64
        }
        _ => -1,
    }
}

/// `s.slice(a, b)` (`0 <= a <= b <= s.units()`) as std's `sliceWide` cuts it when neither end is
/// inside a pair: both ends located, then [`byte_slice`] with the piece's units.
/// For the runtime's tests.
///
/// # Safety
/// `s` must be valid.
pub(crate) unsafe fn unit_slice(s: &VeltStr, a: usize, b: usize) -> VeltStr {
    let (pa, pb) = (unit_pos(s, a), unit_pos(s, b));
    assert!(!pa.1 && !pb.1, "a test cuts inside a pair");
    let mut out = std::mem::MaybeUninit::<VeltStr>::uninit();
    byte_slice(
        s,
        pa.0 as u64,
        pb.0 as u64,
        (b - a) as u64,
        out.as_mut_ptr(),
    );
    out.assume_init()
}

/// The byte offset of UTF-16 unit `unit` of `s` (the pair's when `unit` is its low half; the
/// length past the end), and whether it is a pair's low half: a scan from the start, for the
/// runtime's tests (positions are std's, std/lang/string/positions.velt).
///
/// # Safety
/// `s` must be valid.
unsafe fn unit_pos(s: &VeltStr, unit: usize) -> (usize, bool) {
    let bytes = s.as_bytes();
    let (mut byte, mut at) = (0, 0);
    while byte < bytes.len() {
        let (cp, n) = wtf8::decode_at(bytes, byte);
        let width = if cp >= 0x10000 { 2 } else { 1 };
        if at + width > unit {
            return (byte, unit > at);
        }
        at += width;
        byte += n;
    }
    (bytes.len(), false)
}
