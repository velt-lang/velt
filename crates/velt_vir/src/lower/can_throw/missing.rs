//! For tests: a function whose errors the scan doesn't see, as if it had missed them.

use std::cell::{Cell, RefCell};

thread_local! {
    static IGNORED: RefCell<Option<String>> = const { RefCell::new(None) };
    static PASSES: Cell<usize> = const { Cell::new(0) };
}

/// Does the scan find nothing in the function `name`?
pub(super) fn ignored(name: &str) -> bool {
    IGNORED.with(|i| i.borrow().as_deref() == Some(name))
}

/// A pass ends that found an error to leave a function said to throw nothing.
pub(super) fn missed() {
    PASSES.with(|p| p.set(p.get() + 1));
}

/// `f`, a lowering, where the errors of the function `name` are not seen; and how many of its
/// passes missed one.
pub(crate) fn ignoring_errors_of<T>(name: &str, f: impl FnOnce() -> T) -> (T, usize) {
    IGNORED.with(|i| i.replace(Some(name.to_string())));
    PASSES.with(|p| p.set(0));
    let v = f();
    IGNORED.with(|i| i.replace(None));
    (v, PASSES.with(Cell::get))
}
