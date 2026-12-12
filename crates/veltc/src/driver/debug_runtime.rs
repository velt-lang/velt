//! Whether a build's programs have std's debug checks: the `debug-runtime` condition of std's map
//! (`vpm::imports::DEBUG_RUNTIME`, #2196 track K), under which std compiles in the checking
//! allocator (std/lang/hooks/heap_check.velt), the `VELT_RC_STATS` counters and the invariant
//! checks. A debug `velt`'s programs have them, `velt build --release`'s too; a release `velt`'s
//! (a toolchain's) don't.

/// Whether the program has std's debug checks.
pub(crate) const fn debug_runtime() -> bool {
    cfg!(debug_assertions)
}
