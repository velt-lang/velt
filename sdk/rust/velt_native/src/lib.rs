//! Completing a Velt promise from a Rust crate: the Rust side of `velt.h`
//! (std/ffi/include/velt.h; docs/internals/design/c-ffi.md "Completions").
//!
//! A package's C library can be a Rust crate (`native: { c: { md: { crate: "native/md" } } }`):
//! its `extern "C"` functions are declared in Velt with `declare c` like any C library's. A
//! non-blocking one takes a completion as its last parameter and returns at once; the crate
//! completes the call later, from any thread:
//!
//! ```ignore
//! // Velt: declare c("md") async function md_render(text: CString, done: Completion<string>): void;
//! use velt_native::{Completion, Text};
//!
//! #[no_mangle]
//! pub extern "C" fn md_render(text: *const core::ffi::c_char, done: Completion<Text>) {
//!     let text = unsafe { core::ffi::CStr::from_ptr(text) }.to_string_lossy().into_owned();
//!     std::thread::spawn(move || done.complete(&render(&text)));
//! }
//! ```
//!
//! `Completion<R>` is a `VeltCompletion *` (it is `#[repr(transparent)]`), so the header written
//! from the crate declares the parameter as C's would. It completes the call exactly once:
//! [`Completion::complete`] and [`Completion::fail`] take it by value, and one dropped without
//! either fails the call (`ECANCELED`), so a forgotten completion doesn't keep the program alive.
//!
//! Like velt.h, nothing here is linked by name: every function calls through the table the
//! completion points at, so the crate works as a shared library (a DLL on Windows) as it does as
//! a static one, and with any later Velt (the table's entries are only appended).

#![no_std]

use core::ffi::{c_char, c_void, CStr};
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::{self, NonNull};

/// velt.h's `VELT_H_VERSION`: the table entries this crate uses.
pub const VELT_H_VERSION: usize = 1;

/// velt.h's `VELT_H_ADDRESS_MASK`: the address in a `VeltCompletion *` (48 bits on a 64-bit
/// target); the bits above it are Velt's.
#[cfg(target_pointer_width = "64")]
pub const VELT_H_ADDRESS_MASK: usize = 0xffff_ffff_ffff;
/// velt.h's `VELT_H_ADDRESS_MASK`: the whole word on a 32-bit target.
#[cfg(not(target_pointer_width = "64"))]
pub const VELT_H_ADDRESS_MASK: usize = usize::MAX;

/// velt.h's `VeltCompletion`: what a completion points at, opaque.
#[repr(C)]
pub struct VeltCompletion {
    _private: [u8; 0],
    _opaque: PhantomData<(*mut u8, core::marker::PhantomPinned)>,
}

/// velt.h's `VeltBytes`: an owned `u8[]` or `string` result, whose `data` is a block of `cap`
/// bytes from [`velt_alloc`] (or null when `cap` is 0), the first `len` of them the bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VeltBytes {
    pub data: *mut u8,
    pub len: usize,
    pub cap: usize,
}

/// velt.h's `VeltCompletionFns`, the table a completion points at. Entries are only appended.
#[repr(C)]
pub struct VeltCompletionFns {
    /// The program's `VELT_H_VERSION`: the entries it has.
    pub version: usize,
    pub complete: unsafe extern "C" fn(done: *mut VeltCompletion, result: *const c_void),
    pub fail: unsafe extern "C" fn(
        done: *mut VeltCompletion,
        code: *const c_char,
        message: *const u8,
        len: usize,
    ),
    pub cancelled: unsafe extern "C" fn(done: *const VeltCompletion) -> bool,
    pub alloc:
        unsafe extern "C" fn(done: *mut VeltCompletion, size: usize, align: usize) -> *mut c_void,
}

/// velt.h's `velt_h_fns`: the table `done` points at.
///
/// # Safety
/// `done` is a completion Velt passed and that is not completed yet.
pub unsafe fn velt_h_fns(done: *const VeltCompletion) -> *const VeltCompletionFns {
    let at = done
        .cast::<*const VeltCompletionFns>()
        .map_addr(|a| a & VELT_H_ADDRESS_MASK);
    // SAFETY: the word at a completion's address points at the table (the caller's promise).
    unsafe { *at }
}

/// velt.h's `velt_complete`: completes the call with the result at `result` (not read for a
/// `void` result, may be null then).
///
/// # Safety
/// `done` is a completion not completed yet, and `result` points at a value of the declaration's
/// result type, laid out as C lays it out.
pub unsafe fn velt_complete(done: *mut VeltCompletion, result: *const c_void) {
    unsafe { ((*velt_h_fns(done)).complete)(done, result) }
}

/// velt.h's `velt_fail`: the promise rejects with an `IoError` of `code` (NUL-terminated, or
/// null) and the `len` bytes of UTF-8 at `message`.
///
/// # Safety
/// `done` is a completion not completed yet; `code` is null or NUL-terminated; `message` holds
/// `len` bytes.
pub unsafe fn velt_fail(
    done: *mut VeltCompletion,
    code: *const c_char,
    message: *const u8,
    len: usize,
) {
    unsafe { ((*velt_h_fns(done)).fail)(done, code, message, len) }
}

/// velt.h's `velt_cancelled`: whether nothing awaits the call any more.
///
/// # Safety
/// `done` is a completion not completed yet.
pub unsafe fn velt_cancelled(done: *const VeltCompletion) -> bool {
    unsafe { ((*velt_h_fns(done)).cancelled)(done) }
}

/// velt.h's `velt_alloc`: `size` bytes aligned to `align` (a power of two) for an owned result,
/// from the allocator Velt frees it with; null when there is no memory.
///
/// # Safety
/// `done` is a completion not completed yet.
pub unsafe fn velt_alloc(done: *mut VeltCompletion, size: usize, align: usize) -> *mut c_void {
    unsafe { ((*velt_h_fns(done)).alloc)(done, size, align) }
}

/// A value that crosses to Velt as it is: what a C function returns (a number, `bool`, a raw
/// pointer, a `#[repr(C)]` struct of these).
///
/// # Safety
/// The type's layout is the one the Velt declaration's result type has in C: a `#[repr(C)]`
/// struct whose fields match the `declare c struct`'s, in order.
pub unsafe trait Crossing: Copy {}

macro_rules! crossing {
    ($($t:ty),*) => { $(unsafe impl Crossing for $t {})* };
}
crossing!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64, bool);
unsafe impl<T> Crossing for *const T {}
unsafe impl<T> Crossing for *mut T {}
unsafe impl<T> Crossing for Option<NonNull<T>> {}

/// What a completion completes with: `R` in `Completion<R>`, the Velt promise's result.
///
/// # Safety
/// [`Outcome::complete`] completes `done` exactly once.
pub unsafe trait Outcome {
    /// What [`Completion::complete`] takes.
    type Value<'a>;

    /// Complete `done` with `value`.
    ///
    /// # Safety
    /// `done` is a completion of a call whose result type is this one's, not completed yet.
    #[doc(hidden)]
    unsafe fn complete(done: *mut VeltCompletion, value: Self::Value<'_>);
}

unsafe impl<T: Crossing> Outcome for T {
    type Value<'a> = T;

    unsafe fn complete(done: *mut VeltCompletion, value: T) {
        unsafe { velt_complete(done, ptr::from_ref(&value).cast()) }
    }
}

/// No result (`Completion<void>` in Velt): completed with `()`. (A marker rather than `()`,
/// which the header written from the crate can't name.)
pub enum Void {}

unsafe impl Outcome for Void {
    type Value<'a> = ();

    unsafe fn complete(done: *mut VeltCompletion, _: ()) {
        unsafe { velt_complete(done, ptr::null()) }
    }
}

/// A `u8[]` result (`Completion<u8[]>` in Velt): completed with a byte slice, which is copied
/// into a block of Velt's.
pub enum Bytes {}

/// A `string` result (`Completion<string>` in Velt): completed with a `&str`, which is copied
/// into a block of Velt's.
pub enum Text {}

unsafe impl Outcome for Bytes {
    type Value<'a> = &'a [u8];

    unsafe fn complete(done: *mut VeltCompletion, value: &[u8]) {
        unsafe { complete_bytes(done, value) }
    }
}

unsafe impl Outcome for Text {
    type Value<'a> = &'a str;

    unsafe fn complete(done: *mut VeltCompletion, value: &str) {
        unsafe { complete_bytes(done, value.as_bytes()) }
    }
}

/// Completes `done` with a copy of `bytes` in a block from `velt_alloc` (a `VeltBytes`), or fails
/// it with `ENOMEM` when there is no block.
unsafe fn complete_bytes(done: *mut VeltCompletion, bytes: &[u8]) {
    let mut out = VeltBytes {
        data: ptr::null_mut(),
        len: 0,
        cap: 0,
    };
    if !bytes.is_empty() {
        let block = unsafe { velt_alloc(done, bytes.len(), 1) }.cast::<u8>();
        if block.is_null() {
            let message = "no memory for the result";
            return unsafe { velt_fail(done, c"ENOMEM".as_ptr(), message.as_ptr(), message.len()) };
        }
        // SAFETY: a fresh block of `bytes.len()` bytes.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), block, bytes.len()) };
        out = VeltBytes {
            data: block,
            len: bytes.len(),
            cap: bytes.len(),
        };
    }
    unsafe { velt_complete(done, ptr::from_ref(&out).cast()) }
}

/// The completion of a call to an async C function (velt.h's `VeltCompletion *`), which
/// completes its promise with an `R` once: [`Completion::complete`] or [`Completion::fail`], or,
/// dropped without either, a failure with `ECANCELED`.
///
/// It is a parameter of the crate's `extern "C"` function as velt.h's pointer is of a C one, and
/// can be sent to the thread that completes it.
#[repr(transparent)]
pub struct Completion<R> {
    done: NonNull<VeltCompletion>,
    _result: PhantomData<fn(R)>,
}

// SAFETY: velt.h's functions may be called from any thread.
unsafe impl<R> Send for Completion<R> {}

impl<R> Completion<R> {
    /// The completion behind `done` (a `VeltCompletion *` passed by Velt); `None` for null.
    ///
    /// # Safety
    /// `done` is a completion of a call whose result type is `R`'s, not completed yet, and no
    /// other `Completion` holds it.
    pub unsafe fn from_raw(done: *mut VeltCompletion) -> Option<Self> {
        NonNull::new(done).map(|done| Completion {
            done,
            _result: PhantomData,
        })
    }

    /// The `VeltCompletion *`, which the caller then completes (with velt.h's functions).
    pub fn into_raw(self) -> *mut VeltCompletion {
        ManuallyDrop::new(self).done.as_ptr()
    }

    /// Whether nothing awaits the call any more, so the work may stop early. The call is still
    /// completed (its result is then dropped).
    ///
    /// Cancelled means the task awaiting the call went away (an HTTP request whose client left).
    /// A promise Velt drops without awaiting it is not: this stays `false`, and completing the
    /// call later is harmless (the result is dropped, as a `Promise.race` loser's is).
    pub fn is_cancelled(&self) -> bool {
        // SAFETY: not completed yet: completing takes `self`.
        unsafe { velt_cancelled(self.done.as_ptr()) }
    }

    /// The table's version: the running program's `VELT_H_VERSION`.
    pub fn version(&self) -> usize {
        // SAFETY: not completed yet.
        unsafe { (*velt_h_fns(self.done.as_ptr())).version }
    }

    /// Fails the call: its promise rejects with an `IoError` of `code` (`err.code`, as an errno
    /// name such as `c"ENOENT"`) and `message`.
    pub fn fail(self, code: Option<&CStr>, message: &str) {
        let done = self.into_raw();
        let code = code.map_or(ptr::null(), CStr::as_ptr);
        // SAFETY: not completed yet, and `into_raw` keeps `Drop` from completing it again.
        unsafe { velt_fail(done, code, message.as_ptr(), message.len()) }
    }
}

impl<R: Outcome> Completion<R> {
    /// Completes the call with `value`: a number, `bool`, pointer or `#[repr(C)]` struct as it
    /// is, `()` for [`Void`], a byte slice for [`Bytes`] and a `&str` for [`Text`] (copied).
    pub fn complete(self, value: R::Value<'_>) {
        let done = self.into_raw();
        // SAFETY: not completed yet, of a call whose result is `R` (`from_raw`'s promise, or the
        // declaration the header check compared with the crate's function).
        unsafe { R::complete(done, value) }
    }
}

impl<R> Drop for Completion<R> {
    /// A completion dropped without completing fails the call, rather than keeping the program
    /// waiting for good.
    fn drop(&mut self) {
        let message = "the native code dropped the call's completion without completing it";
        // SAFETY: not completed yet: completing takes `self` without dropping it.
        unsafe {
            velt_fail(
                self.done.as_ptr(),
                c"ECANCELED".as_ptr(),
                message.as_ptr(),
                message.len(),
            )
        }
    }
}

impl<R> core::fmt::Debug for Completion<R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Completion").field(&self.done).finish()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::{String, ToString};
    use std::sync::Mutex;
    use std::vec::Vec;

    /// What the fake table's functions were called with, in order.
    static CALLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" fn complete(_done: *mut VeltCompletion, result: *const c_void) {
        CALLS
            .lock()
            .unwrap()
            .push(std::format!("complete {:p}", result));
    }

    unsafe extern "C" fn fail(
        _done: *mut VeltCompletion,
        code: *const c_char,
        message: *const u8,
        len: usize,
    ) {
        let code = if code.is_null() {
            "-".to_string()
        } else {
            unsafe { CStr::from_ptr(code) }
                .to_str()
                .unwrap()
                .to_string()
        };
        let message = unsafe { core::slice::from_raw_parts(message, len) };
        let message = core::str::from_utf8(message).unwrap();
        CALLS
            .lock()
            .unwrap()
            .push(std::format!("fail {code} {message}"));
    }

    unsafe extern "C" fn cancelled(_done: *const VeltCompletion) -> bool {
        CALLS.lock().unwrap().push("cancelled".into());
        true
    }

    unsafe extern "C" fn alloc(
        _done: *mut VeltCompletion,
        size: usize,
        align: usize,
    ) -> *mut c_void {
        CALLS
            .lock()
            .unwrap()
            .push(std::format!("alloc {size} {align}"));
        let block = std::boxed::Box::leak(std::vec![0u8; size].into_boxed_slice());
        block.as_mut_ptr().cast()
    }

    static FNS: VeltCompletionFns = VeltCompletionFns {
        version: 7,
        complete,
        fail,
        cancelled,
        alloc,
    };

    /// A completion as Velt makes one: a word pointing at the table, its address with Velt's bits
    /// set above the mask (on a 64-bit target).
    fn completion<R>(word: &'static mut *const VeltCompletionFns) -> Completion<R> {
        *word = &FNS;
        let tag = if usize::BITS > 32 { 0x5a5a << 48 } else { 0 };
        let done = ptr::from_mut(word)
            .cast::<VeltCompletion>()
            .map_addr(|a| a | tag);
        unsafe { Completion::from_raw(done) }.unwrap()
    }

    fn word() -> &'static mut *const VeltCompletionFns {
        std::boxed::Box::leak(std::boxed::Box::new(ptr::null()))
    }

    /// The tests share the record of calls: one at a time.
    static ONE: Mutex<()> = Mutex::new(());

    fn calls(f: impl FnOnce()) -> Vec<String> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        CALLS.lock().unwrap().clear();
        f();
        core::mem::take(&mut *CALLS.lock().unwrap())
    }

    #[test]
    fn the_types_have_velt_h_s_layout() {
        let word = core::mem::size_of::<usize>();
        assert_eq!(core::mem::size_of::<VeltCompletionFns>(), 5 * word);
        assert_eq!(core::mem::size_of::<VeltBytes>(), 3 * word);
        assert_eq!(core::mem::size_of::<Completion<i64>>(), word);
        assert_eq!(core::mem::size_of::<Option<Completion<i64>>>(), word);
    }

    #[test]
    fn a_completion_calls_through_the_table_its_masked_address_points_at() {
        let log = calls(|| {
            let done = completion::<i64>(word());
            assert_eq!(done.version(), 7);
            assert!(done.is_cancelled());
            done.complete(42);
        });
        assert_eq!(log.len(), 2, "{log:?}");
        assert_eq!(log[0], "cancelled");
        assert!(log[1].starts_with("complete 0x"), "{log:?}");
    }

    #[test]
    fn a_failure_passes_its_code_and_message() {
        let log = calls(|| {
            completion::<i64>(word()).fail(Some(c"ENOENT"), "no such file");
            completion::<Void>(word()).fail(None, "plain");
        });
        assert_eq!(log, ["fail ENOENT no such file", "fail - plain"]);
    }

    #[test]
    fn bytes_and_text_are_copied_into_a_block_of_velt_s() {
        let log = calls(|| {
            completion::<Bytes>(word()).complete(&[1, 2, 3]);
            completion::<Text>(word()).complete("héllo");
            completion::<Text>(word()).complete("");
        });
        assert_eq!(log.len(), 5, "{log:?}");
        assert_eq!(log[0], "alloc 3 1");
        assert_eq!(log[2], "alloc 6 1");
        // The empty string allocates nothing.
        assert!(log[4].starts_with("complete"), "{log:?}");
    }

    #[test]
    fn a_completion_dropped_without_completing_fails_the_call_once() {
        let log = calls(|| {
            drop(completion::<i64>(word()));
            let raw = completion::<i64>(word()).into_raw();
            assert!(!raw.is_null());
        });
        assert_eq!(
            log,
            ["fail ECANCELED the native code dropped the call's completion without completing it"]
        );
    }

    #[test]
    fn nothing_completes_with_no_result() {
        let log = calls(|| completion::<Void>(word()).complete(()));
        assert_eq!(log, ["complete 0x0"]);
    }

    #[test]
    fn a_null_completion_is_none() {
        assert!(unsafe { Completion::<i64>::from_raw(ptr::null_mut()) }.is_none());
    }
}
