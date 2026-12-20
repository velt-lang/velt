// What `velt` exports for std's hook library on Windows, by name (veltc `build.rs` includes this
// file to write `velt.exe`'s export list; velt_link `hook_library.rs` writes the library's import
// library from the same names). Linux and macOS export these by pattern instead. The tests of
// `process_statics.rs` and `calls_out.rs` check the lists against the words, mimalloc's functions
// and the forwards `velt` defines (src/dev/host.c).

/// The words of std's process statics (src/dev/host.c): data, which a library
/// reaches through its import address table (the objects declare them `dllimport` on Windows).
pub const HOST_DATA: &[&str] = &[
    "velt_process_str_epoch",
    "velt_process_clock_frequency",
    "velt_process_heap_check",
];

/// Mimalloc's functions std's heap hooks call (src/dev/process_statics.rs `mimalloc`) and the
/// forwards of the hooks std's objects call out to (src/dev/host.c).
pub const HOST_FUNCTIONS: &[&str] = &[
    "mi_malloc",
    "mi_malloc_aligned",
    "mi_realloc",
    "mi_realloc_aligned",
    "mi_free",
    "mi_zalloc",
    "mi_zalloc_aligned",
    "mi_option_set_default",
    "mi_collect",
    "_V3stdP4langP5hooksP6stdoutN8writeStr",
    "_V3stdP4langP5hooksP6stdoutN9writeByte",
    "_V3stdP4langP5hooksP6stdoutN12flushForExit",
    "_V3stdP4langP5hooksP5panicN9panicExit",
    "_V3stdP4langP5hooksP6stdoutN10initOutput",
];
