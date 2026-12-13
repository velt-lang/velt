//! The counts of the debug runtime's `rc stats:` report (`VELT_RC_STATS=1`): `blocks=A/F` counts
//! the blocks generated code and std allocate and free (`velt_heap_alloc` / `velt_heap_free`), and
//! `alloc=`/`free=` the heap string buffers the runtime's own string code makes and frees. A
//! buffer is counted by the side that makes it and by the side that frees it, and since std frees
//! buffers the runtime made (#2196 track K, S4: std's `strDrop`), neither pair balances alone:
//! only their sum does. A leak check compares the sums ([`balance`]).
#![allow(dead_code)]

/// `(allocated, freed)` in the report in `text` (a `rc stats:` line, or a whole stderr: its first
/// `blocks=`, `alloc=` and `free=` words): its blocks plus its heap strings. `None` without a
/// `blocks=` count; a report without string counts has none of them.
pub fn balance(text: &str) -> Option<(u64, u64)> {
    let field = |name: &str| text.split_whitespace().find_map(|w| w.strip_prefix(name));
    let (a, f) = field("blocks=")?.split_once('/')?;
    let count = |name: &str| field(name).map_or(Some(0), |v| v.parse::<u64>().ok());
    let allocated = a.parse::<u64>().ok()?.checked_add(count("alloc=")?)?;
    let freed = f.parse::<u64>().ok()?.checked_add(count("free=")?)?;
    Some((allocated, freed))
}

/// The last `rc stats:` report line of `stderr`.
pub fn last_report(stderr: &str) -> Option<&str> {
    stderr.lines().rev().find(|l| l.starts_with("rc stats:"))
}
