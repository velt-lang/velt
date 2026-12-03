//! Code units scanned to count a string's units (`wtf8::count_units`), counted per thread in
//! unit tests only: cost tests check that an operation stays linear by counting this work,
//! never by timing it. Other builds compile the hook to nothing.

#[cfg(test)]
thread_local! {
    static SCANNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `n` more code units (or bytes, for a count) were scanned.
#[inline(always)]
pub(crate) fn scanned(_n: usize) {
    #[cfg(test)]
    SCANNED.with(|c| c.set(c.get() + _n));
}

/// The units this thread scanned so far.
#[cfg(test)]
pub(crate) fn total() -> usize {
    SCANNED.with(|c| c.get())
}
