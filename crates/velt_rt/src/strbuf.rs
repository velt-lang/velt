//! `VeltStrBuf`: a growable string builder with the `VeltStr` layout (`velt_rt_strbuf_*`).
//!
//! The compiler uses it for template literals, chains of `+`, and generated `JSON.stringify` /
//! print glue, so building a string of `n` parts costs O(total length) instead of O(n²).
//! Because the layout is `VeltStr`'s, `finish` is a move (no copy). A builder starts inline and
//! only allocates once the text passes 23 bytes, so short template literals never touch the heap.
//! Appending to a builder is appending to a string (`velt_rt_str_append`, the one append path):
//! in place when it is inline with room or the only reference to its heap buffer, otherwise the
//! text moves to a fresh buffer first (strings are immutable values: other copies never see the
//! append). Text that is not a string is appended as a view of its bytes (lowering's literal
//! text, std/lang/string/push_bytes.velt). What is left here makes, takes over, commits and
//! finishes builders: buffer operations, which move to std with the buffer itself
//! (docs/internals/design/string-core.md, S4).

use crate::str::VeltStr;

/// Identical to `VeltStr` (size 24, align 8).
pub type VeltStrBuf = VeltStr;

/// `new StrBuf(cap)`: empty builder with room for `cap` bytes (a hint of at most 23 starts
/// inline, larger ones allocate up front: appending to a heap buffer is the fastest path). The
/// hint is clamped to the largest string: a template sized from its parts adds the widest a
/// number can be, which may exceed it for a result that still fits.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_new(cap: u64, out: *mut VeltStrBuf) {
    let cap = usize::try_from(cap)
        .unwrap_or(usize::MAX)
        .min(crate::str::MAX_CAPACITY);
    out.write(VeltStr::with_capacity(cap));
}

/// A builder made from `part`, an owned string the caller gives up, with `head` in front of it
/// and room for `cap` bytes (clamped like `velt_rt_strbuf_new`'s hint): when `part` is the only
/// reference to a heap buffer of its own, that buffer becomes the builder
/// ([`VeltStr::prepend_in_place`]), `*out` gets it, `*part` is left empty and the result is 1.
/// Otherwise the result is 0 and neither `*part` nor `*out` is touched. A template literal tries
/// this with its longest part before allocating a builder (rt_abi_async.md §12.1).
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_adopt(
    part: *mut VeltStr,
    head: *const VeltStr,
    cap: u64,
    out: *mut VeltStrBuf,
) -> u8 {
    let cap = usize::try_from(cap)
        .unwrap_or(usize::MAX)
        .min(crate::str::MAX_CAPACITY);
    if !(*part).prepend_in_place(&*head, cap) {
        return 0;
    }
    out.write(part.replace(VeltStr::empty()));
    1
}

/// The `n` bytes written after the builder's text (in its spare room) become part of it: UTF-8,
/// ASCII when `ascii` is 1 (not counted then).
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_commit(buf: *mut VeltStrBuf, n: u64, ascii: u8) {
    (*buf).commit(n as usize, ascii != 0);
}

/// Append `s` as a string inside a container prints in `console.log` (node's `util.inspect`
/// quoting and escaping, `crate::inspect`).
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_push_inspect_str(buf: *mut VeltStrBuf, s: *const VeltStr) {
    // Escaped into scratch space first, so `s` may be the builder itself.
    (*buf).push_with(|b| crate::inspect::push_inspect_string(b, (*s).as_bytes()));
}

/// Append `s` as an object key in `console.log` (bare if it is an identifier, else quoted).
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_push_inspect_key(buf: *mut VeltStrBuf, s: *const VeltStr) {
    (*buf).push_with(|b| crate::inspect::push_inspect_key(b, (*s).as_bytes()));
}

/// Move the built string to `*out` and leave `*buf` empty (still usable). A short result built
/// in a heap buffer moves inline (the buffer is freed), so copying it later is free.
#[no_mangle]
pub unsafe extern "C" fn velt_rt_strbuf_finish(buf: *mut VeltStrBuf, out: *mut VeltStr) {
    out.write(buf.replace(VeltStr::empty()).compact());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::str::velt_rt_str_append;
    use std::mem::MaybeUninit;

    fn new_buf(cap: u64) -> VeltStrBuf {
        let mut b = MaybeUninit::uninit();
        unsafe { velt_rt_strbuf_new(cap, b.as_mut_ptr()) };
        unsafe { b.assume_init() }
    }

    /// Append static text, as lowering appends its literal text.
    fn push(b: &mut VeltStrBuf, text: &'static str) {
        unsafe { velt_rt_str_append(b, &VeltStr::from_static(text.as_bytes())) };
    }

    fn finish(mut b: VeltStrBuf) -> String {
        let mut out = MaybeUninit::uninit();
        unsafe { velt_rt_strbuf_finish(&mut b, out.as_mut_ptr()) };
        let mut s = unsafe { out.assume_init() };
        let text = String::from_utf8(unsafe { s.as_bytes() }.to_vec()).unwrap();
        unsafe { s.release() };
        assert!(b.is_empty() && b.is_static());
        text
    }

    #[test]
    fn short_results_stay_inline() {
        let mut b = new_buf(8);
        push(&mut b, "line 123456");
        push(&mut b, ": fizz ok");
        assert!(b.is_inline());
        assert_eq!(finish(b), "line 123456: fizz ok");
    }

    #[test]
    fn a_short_heap_result_moves_inline() {
        let mut b = new_buf(64);
        assert!(b.is_heap());
        push(&mut b, "short");
        let mut out = MaybeUninit::uninit();
        unsafe { velt_rt_strbuf_finish(&mut b, out.as_mut_ptr()) };
        let out = unsafe { out.assume_init() };
        assert!(out.is_inline());
        assert_eq!(unsafe { out.as_bytes() }, b"short");
    }

    /// `velt_rt_strbuf_adopt(part, head, cap)`: the builder (taken over or not) and `part`.
    fn adopt(part: &mut VeltStr, head: &VeltStr, cap: u64) -> Option<VeltStrBuf> {
        let mut out = MaybeUninit::uninit();
        match unsafe { velt_rt_strbuf_adopt(part, head, cap, out.as_mut_ptr()) } {
            0 => None,
            _ => Some(unsafe { out.assume_init() }),
        }
    }

    fn long(text: &str) -> VeltStr {
        let s = VeltStr::from_text(text);
        assert!(s.is_heap(), "{text:?} must not fit inline");
        s
    }

    #[test]
    fn adopting_a_unique_part_reuses_its_buffer() {
        let body = "<html><body>a page body longer than an inline string</body></html>";
        let mut part = long(body);
        let head = VeltStr::from_static(b"<!DOCTYPE html>");
        let mut b = adopt(&mut part, &head, 200).expect("a unique heap part is reused");
        assert!(
            part.is_empty() && part.is_static(),
            "the part is left empty"
        );
        push(&mut b, "!");
        assert_eq!(finish(b), format!("<!DOCTYPE html>{body}!"));
    }

    #[test]
    fn adopting_with_an_empty_head_only_grows() {
        let body = "rows rows rows rows rows rows rows rows rows";
        let mut part = long(body);
        let mut b = adopt(&mut part, &VeltStr::empty(), 0).expect("reused");
        push(&mut b, "</table>");
        assert_eq!(finish(b), format!("{body}</table>"));
    }

    #[test]
    fn a_shared_or_borrowed_part_is_not_adopted() {
        let head = VeltStr::from_static(b"head:");
        // Used twice: the buffer has two references.
        let mut part = long("a string with a second reference to it");
        let mut other = unsafe { part.share() };
        assert!(adopt(&mut part, &head, 64).is_none());
        assert_eq!(
            unsafe { part.as_bytes() },
            b"a string with a second reference to it"
        );
        unsafe { other.release() };
        // A slice of another string's buffer (here the only reference to it).
        let mut whole = long("0123456789 a slice in the middle of a buffer 0123456789");
        let mut slice = unsafe { whole.substring(11, 44) };
        unsafe { whole.release() };
        assert!(slice.is_heap());
        assert!(adopt(&mut slice, &head, 64).is_none());
        assert_eq!(
            unsafe { slice.as_bytes() },
            b"a slice in the middle of a buffer"
        );
        unsafe { slice.release() };
        // A literal and an inline string own no heap buffer.
        let mut lit = VeltStr::from_static(b"a literal that is longer than twenty-three bytes");
        assert!(adopt(&mut lit, &head, 64).is_none());
        let mut short = VeltStr::from_text("short");
        assert!(short.is_inline() && adopt(&mut short, &head, 64).is_none());
    }

    #[test]
    fn adopting_keeps_utf16_counts() {
        // A non-ASCII part has the header any head needs; its units add up.
        let body = "フレームワークのベンチマーク, non-ASCII";
        let mut part = long(body);
        let head = VeltStr::from_text("é: ");
        let b = adopt(&mut part, &head, 0).expect("reused");
        let want = format!("é: {body}");
        assert_eq!(b.units(), want.encode_utf16().count());
        assert_eq!(finish(b), want);
        // An ASCII part's buffer has no header, which a non-ASCII result needs: not reused.
        let mut ascii = long("plain ASCII text past the inline limit");
        assert!(adopt(&mut ascii, &head, 0).is_none());
        unsafe { ascii.release() };
        // A head with a lone surrogate could join the part's text: not reused.
        let lone = VeltStr::from_bytes(&[0xED, 0xA0, 0x80]);
        let mut part = long("ありがとうございます、もう一度");
        assert!(adopt(&mut part, &lone, 0).is_none());
        unsafe { part.release() };
    }

    #[test]
    fn a_buffer_with_breadcrumbs_is_not_adopted() {
        // A long non-ASCII string that has been indexed: its breadcrumbs locate the text where
        // it is, so it must not move behind a head.
        let text = "日本語のテキスト".repeat(3 * 64);
        let mut part = long(&text);
        unsafe { crate::str::attach_crumbs_for_test(&part) };
        assert!(adopt(&mut part, &VeltStr::from_static(b"<p>"), 0).is_none());
        assert_eq!(unsafe { part.as_bytes() }, text.as_bytes());
        unsafe { part.release() };
    }

    #[test]
    fn a_buffer_with_remembered_positions_is_not_adopted() {
        // A position translated in a slice is remembered for the slice's buffer (`REMEMBERED`);
        // once the slice is gone the buffer is unique again, and still must not move.
        let text = "ありがとうございます、".repeat(2 * 64);
        let mut whole = long(&text);
        let mut slice = unsafe { whole.substring(3, text.len() - 3) };
        assert!(
            format!("{slice:?}").starts_with("VeltStr(slice"),
            "{slice:?}"
        );
        unsafe { slice.mark_remembered() };
        unsafe { slice.release() };
        assert!(adopt(&mut whole, &VeltStr::from_static(b"<p>"), 0).is_none());
        assert_eq!(unsafe { whole.as_bytes() }, text.as_bytes());
        unsafe { whole.release() };
    }
}
