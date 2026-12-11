//! Strings as the runtime still reads them (rt_abi.md "Strings"): the 24-byte `VeltStr` value.
//!
//! std makes, copies, grows and frees every string (std/lang/hooks/str_core.velt, std/lang/string/;
//! docs/internals/design/string-core.md). What is left of the runtime only reads a string it is
//! handed (WebAssembly's output and its top-level `await` site), so this is the value's layout and
//! its bytes, nothing that allocates or counts. The three forms, told apart by the last word:
//! - **static / borrowed** (`w2 == 0`): `{ptr, units << 32 | len, 0}`; the all-zero value is the
//!   empty string.
//! - **inline** (top bit of byte 23 set): up to 23 bytes in the value itself; byte 23 is
//!   `0x80 | len`, plus flags std reads.
//! - **heap** (`w2 > 0` as `i64`): `{ptr, units << 32 | len, cap}`, `ptr` the first byte of the
//!   text in a counted buffer of std's; a slice's `ptr` points inside another string's buffer.

// Its string counters (`retain`, `release`, `alloc`, `free`) have no caller left; they go with
// the block counts once those are std's.
#[allow(dead_code)]
pub mod stats;

#[cfg(not(target_endian = "little"))]
compile_error!("the VeltStr inline form assumes a little-endian target");

/// Byte 23 of an inline string has this bit set.
const INLINE: u8 = 0x80;
/// The byte length in byte 23 of an inline string.
const INLINE_LEN: u8 = 0x1f;
/// Where byte 23 lies.
const TAG: usize = 23;

/// A Velt string: 24 bytes, align 8 (vir::STR_AGG). See the module docs for the three forms.
#[repr(C)]
pub struct VeltStr {
    /// The pointer of the static / heap forms, as a full word so the struct has no padding: on
    /// 32-bit targets (wasm32) bytes 4..8 of an inline string would otherwise be padding, which
    /// field-wise copies do not preserve.
    w0: u64,
    w1: u64,
    w2: u64,
}

const _: () = assert!(std::mem::size_of::<VeltStr>() == 24 && std::mem::align_of::<VeltStr>() == 8);

impl std::fmt::Debug for VeltStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // SAFETY: a VeltStr handed to Rust code is valid by the ABI contract.
        let text = String::from_utf8_lossy(unsafe { self.as_bytes() });
        write!(f, "VeltStr({text:?})")
    }
}

impl VeltStr {
    /// The empty string (all zero).
    pub const fn empty() -> VeltStr {
        VeltStr {
            w0: 0,
            w1: 0,
            w2: 0,
        }
    }

    /// A string that borrows static UTF-8 text (the static form: never freed).
    pub fn from_static(text: &'static str) -> VeltStr {
        let units: usize = text.chars().map(char::len_utf16).sum();
        VeltStr {
            w0: text.as_ptr() as usize as u64,
            w1: ((units as u64) << 32) | text.len() as u64,
            w2: 0,
        }
    }

    /// Byte 23: `0x80 | len` and flags in the inline form, the top byte of `w2` otherwise.
    #[inline]
    fn tag(&self) -> u8 {
        // SAFETY: byte 23 of a 24-byte value.
        unsafe { *(self as *const VeltStr as *const u8).add(TAG) }
    }

    /// A string of the heap form over `text` with a `cap` word of `cap` (not 0): what std makes,
    /// for tests of code that reads one. Nothing frees `text` through it.
    #[cfg(test)]
    pub fn heap_form(text: &'static str, cap: u64) -> VeltStr {
        let s = VeltStr::from_static(text);
        VeltStr { w2: cap, ..s }
    }

    /// Is the text stored in the value itself?
    #[inline]
    pub fn is_inline(&self) -> bool {
        self.tag() & INLINE != 0
    }

    /// Is it the static form (a literal, or bytes it borrows)?
    #[inline]
    pub fn is_static(&self) -> bool {
        !self.is_inline() && self.w2 == 0
    }

    /// Is it the heap form (a counted buffer of std's)?
    #[inline]
    pub fn is_heap(&self) -> bool {
        !self.is_inline() && self.w2 != 0
    }

    /// Byte length.
    #[inline]
    pub fn len(&self) -> usize {
        let tag = self.tag();
        if tag & INLINE != 0 {
            (tag & INLINE_LEN) as usize
        } else {
            self.w1 as u32 as usize
        }
    }

    /// Is the string empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The string's bytes (WTF-8).
    ///
    /// # Safety
    /// `self` must be a valid string per the layout contract, whose bytes outlive the borrow.
    #[inline]
    pub unsafe fn as_bytes(&self) -> &[u8] {
        let n = self.len();
        if n == 0 {
            return &[];
        }
        let data = if self.is_inline() {
            self as *const VeltStr as *const u8
        } else {
            self.w0 as usize as *const u8
        };
        std::slice::from_raw_parts(data, n)
    }

    /// Append the text's UTF-8 to `out` (the output path): its bytes, with one U+FFFD in place of
    /// each lone surrogate. In canonical WTF-8 a pair is one 4-byte sequence, so every `ED A0..BF`
    /// lead is a lone surrogate's 3 bytes, which U+FFFD's 3 bytes replace (the output keeps the
    /// string's byte length).
    ///
    /// # Safety
    /// As [`Self::as_bytes`].
    pub unsafe fn extend_utf8(&self, out: &mut Vec<u8>) {
        let bytes = self.as_bytes();
        let start = out.len();
        out.extend_from_slice(bytes);
        let text = &mut out[start..];
        let mut i = 0;
        while i + 2 < text.len() {
            if text[i] == 0xED && text[i + 1] >= 0xA0 {
                text[i..i + 3].copy_from_slice("\u{FFFD}".as_bytes());
                i += 3;
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VeltStr;

    /// An inline string as std writes it: its bytes, then `0x80 | len` in byte 23.
    fn inline(text: &[u8]) -> VeltStr {
        let mut v = [0u8; 24];
        v[..text.len()].copy_from_slice(text);
        v[23] = 0x80 | text.len() as u8;
        // SAFETY: 24 bytes of the value's layout.
        unsafe { std::mem::transmute::<[u8; 24], VeltStr>(v) }
    }

    #[test]
    fn each_form_gives_its_bytes() {
        let s = VeltStr::from_static("héllo");
        assert!(!s.is_inline());
        assert_eq!(s.len(), 6);
        // SAFETY: static text.
        assert_eq!(unsafe { s.as_bytes() }, "héllo".as_bytes());
        assert_eq!(s.w1 >> 32, 5);
        let i = inline(b"abc");
        assert!(i.is_inline());
        // SAFETY: the value holds its bytes.
        assert_eq!(unsafe { i.as_bytes() }, b"abc");
        let full = inline(&[b'x'; 23]);
        assert_eq!(full.len(), 23);
        // SAFETY: the value holds its bytes.
        assert_eq!(unsafe { full.as_bytes() }, &[b'x'; 23][..]);
        let empty = VeltStr::empty();
        assert!(empty.is_empty() && !empty.is_inline());
        // SAFETY: the empty string has no bytes.
        assert_eq!(unsafe { empty.as_bytes() }, b"");
    }

    /// Output text: lone surrogates (WTF-8 `ED A0..BF xx`) become U+FFFD, a pair (one 4-byte
    /// sequence) and other text stay as they are.
    #[test]
    fn output_text_replaces_each_lone_surrogate() {
        // "a", lone high D83D, "b", the pair of U+1F600, lone low DE00, "é".
        let wtf8: &'static [u8] = &[
            b'a', 0xED, 0xA0, 0xBD, b'b', 0xF0, 0x9F, 0x98, 0x80, 0xED, 0xB8, 0x80, 0xC3, 0xA9,
        ];
        let s = VeltStr {
            w0: wtf8.as_ptr() as usize as u64,
            w1: ((7u64) << 32) | wtf8.len() as u64,
            w2: 0,
        };
        let mut out = b">".to_vec();
        // SAFETY: static bytes.
        unsafe { s.extend_utf8(&mut out) };
        assert_eq!(
            String::from_utf8(out).unwrap(),
            ">a\u{FFFD}b\u{1F600}\u{FFFD}é"
        );
        // A lone surrogate at the very end, inline.
        let mut v = [0u8; 24];
        v[..4].copy_from_slice(&[b'x', 0xED, 0xBF, 0xBF]);
        v[22] = 2;
        v[23] = 0x80 | 0x40 | 0x20 | 4;
        // SAFETY: 24 bytes of the value's layout.
        let i = unsafe { std::mem::transmute::<[u8; 24], VeltStr>(v) };
        let mut out = Vec::new();
        // SAFETY: the value holds its bytes.
        unsafe { i.extend_utf8(&mut out) };
        assert_eq!(String::from_utf8(out).unwrap(), "x\u{FFFD}");
    }

    /// A heap string's bytes are read at `ptr` whatever its `cap` word holds.
    #[test]
    fn a_heap_string_is_read_at_its_pointer() {
        let text = "a heap string's text, longer than 23 bytes";
        let s = VeltStr::heap_form(text, 64);
        assert!(s.is_heap() && !s.is_static() && !s.is_inline());
        // SAFETY: `text` outlives `s`.
        assert_eq!(unsafe { s.as_bytes() }, text.as_bytes());
    }
}
