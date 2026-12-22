//! Markdown to HTML with pulldown-cmark, as C functions a Velt package declares with `declare c`
//! (`src/cmark.velt`). The header the package's declarations are checked against is written from
//! this file: the functions, and the option bits as `#define`s.

use std::ffi::{c_char, CStr};

use pulldown_cmark::{html, Options, Parser};
use velt_native::{Completion, Text};

/// GitHub's tables.
pub const CMARK_TABLES: u32 = 1;
/// `~~struck~~` text.
pub const CMARK_STRIKETHROUGH: u32 = 2;
/// `- [x]` list items.
pub const CMARK_TASKLISTS: u32 = 4;
/// `[^1]` footnotes.
pub const CMARK_FOOTNOTES: u32 = 8;
/// Curly quotes, dashes and ellipses.
pub const CMARK_SMART_PUNCTUATION: u32 = 16;

fn options(bits: u32) -> Options {
    let mut o = Options::empty();
    for (bit, option) in [
        (CMARK_TABLES, Options::ENABLE_TABLES),
        (CMARK_STRIKETHROUGH, Options::ENABLE_STRIKETHROUGH),
        (CMARK_TASKLISTS, Options::ENABLE_TASKLISTS),
        (CMARK_FOOTNOTES, Options::ENABLE_FOOTNOTES),
        (CMARK_SMART_PUNCTUATION, Options::ENABLE_SMART_PUNCTUATION),
    ] {
        if bits & bit != 0 {
            o.insert(option);
        }
    }
    o
}

fn render(text: &str, bits: u32) -> String {
    // About what the HTML of prose takes; the string grows if it needs more.
    let mut out = String::with_capacity(text.len() + text.len() / 2);
    html::push_html(&mut out, Parser::new_ext(text, options(bits)));
    out
}

/// The HTML of the `len` bytes of UTF-8 at `text`: a block of `*out_len` bytes the caller frees
/// with [`cmark_free`]. Never null (an empty result is a dangling, aligned address).
///
/// # Safety
/// `text` points at `len` bytes of UTF-8, read for the call only; `out_len` is writable.
#[no_mangle]
pub unsafe extern "C" fn cmark_to_html(
    text: *const u8,
    len: usize,
    options: u32,
    out_len: *mut usize,
) -> *mut u8 {
    // SAFETY: the caller passes `len` bytes of UTF-8 (a Velt `StrBytes` is well-formed UTF-8).
    let text = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, len)) };
    let html = render(text, options).into_bytes().into_boxed_slice();
    // SAFETY: the caller passes a writable `size_t`.
    unsafe { *out_len = html.len() };
    Box::into_raw(html).cast::<u8>()
}

/// Frees a result of [`cmark_to_html`].
///
/// # Safety
/// `html` and `len` are a result of `cmark_to_html` and its length, not freed yet.
#[no_mangle]
pub unsafe extern "C" fn cmark_free(html: *mut u8, len: usize) {
    // SAFETY: as the caller promises, the box `cmark_to_html` gave away.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(html, len)) });
}

/// [`cmark_to_html`] on a thread of its own, for a document long enough that rendering it should
/// not hold up the caller's: the call completes with the HTML as a Velt `string`.
///
/// # Safety
/// `text` is NUL-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn cmark_to_html_async(
    text: *const c_char,
    options: u32,
    done: Completion<Text>,
) {
    // SAFETY: as the caller promises.
    let text = unsafe { CStr::from_ptr(text) };
    // Copied here, so the thread holds nothing of the caller's.
    let text = text.to_string_lossy().into_owned();
    std::thread::spawn(move || done.complete(&render(&text, options)));
}
