//! Markdown to HTML with pulldown-cmark, as C functions a Velt package declares with `declare c`
//! (`src/cmark.velt`). The header the package's declarations are checked against is written from
//! this file: the functions, the struct of a result, and the option bits as `#define`s.

use std::ffi::{c_char, CStr};

use pulldown_cmark::{html, Options, Parser};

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

/// A block of HTML the caller frees with [`cmark_free`]: `len` bytes of UTF-8 at `data`, never
/// null (an empty result is a dangling, aligned address).
#[repr(C)]
pub struct CmarkHtml {
    pub data: *mut u8,
    pub len: usize,
}

fn give_away(html: String) -> CmarkHtml {
    let html = html.into_bytes().into_boxed_slice();
    let len = html.len();
    CmarkHtml {
        data: Box::into_raw(html).cast::<u8>(),
        len,
    }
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
    let html = give_away(render(text, options));
    // SAFETY: the caller passes a writable `size_t`.
    unsafe { *out_len = html.len };
    html.data
}

/// The HTML of the NUL-terminated UTF-8 at `text`, read for the call only, as a block the caller
/// frees with [`cmark_free`]. It blocks while it renders: Velt declares it `async`, and calls it
/// on a thread of the library's pool.
///
/// # Safety
/// `text` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn cmark_render(text: *const c_char, options: u32) -> CmarkHtml {
    // SAFETY: as the caller promises. Read in place: a Velt `CString` is UTF-8, so nothing is
    // copied.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    give_away(render(&text, options))
}

/// Frees a result of [`cmark_to_html`] or [`cmark_render`].
///
/// # Safety
/// `html` and `len` are such a result's block and length, not freed yet.
#[no_mangle]
pub unsafe extern "C" fn cmark_free(html: *mut u8, len: usize) {
    // SAFETY: as the caller promises, the box `give_away` gave away.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(html, len)) });
}
