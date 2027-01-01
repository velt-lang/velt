use std::collections::HashSet;
use std::ffi::{c_char, CStr};

/// The distinct words of a NUL-terminated string, counted on another thread.
///
/// # Safety
/// `text` points to a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn words_distinct(text: *const c_char) -> usize {
    // SAFETY: the caller passes a NUL-terminated string.
    let text = unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    std::thread::spawn(move || text.split_whitespace().collect::<HashSet<_>>().len())
        .join()
        .unwrap_or(0)
}

/// A panic that unwinds and is caught, which needs the program's unwind tables.
#[no_mangle]
pub extern "C" fn words_caught() -> i32 {
    std::panic::set_hook(Box::new(|_| {}));
    std::panic::catch_unwind(|| std::panic::panic_any(7)).map_or_else(
        |payload| payload.downcast_ref::<i32>().copied().unwrap_or(-1),
        |()| 0,
    )
}
