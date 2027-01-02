//! The std goldens wasm_goldens.rs runs on wasm32-wasip1, apart from it (its size).

/// The wasm32-wasip1 goldens: every file with an `.out` in these directories,
pub const WASI_DIRS: &[&str] = &["m1", "m2", "m3", "m4", "lang"];
/// and these of `std/`: the SIMD programs, whose vectors are WebAssembly `v128` values there,
/// the std code written with them, `random` (its seed is WASI's, through wasi-libc),
/// `crypto`, `crypto_random_int` and `uuid` (the OS's random bytes are WASI's too,
/// std/lang/random/os_wasi.velt), `clock_reads` (the clocks are WASI's too),
/// `process_env_cwd_portable` and `process_chdir_symlinks` (the environment and working directory
/// are wasi-libc's), `fs_mapped_file_portable`, `fs_mapped_counted_portable` and
/// `fs_mapped_copy_targets` (a `MappedFile` is memory of its own there), `fs_rename_copy`,
/// `fs_links_errors`, `fs_symlinks` and `fs_copy_mode` (renaming, copying with Node's modes, and
/// links are wasi-libc's calls, std/fs/paths/wasi.velt, with Node's errors from WASI's errno
/// numbers; the links not on Windows hosts, [`WASI_STD_NOT_ON_WINDOWS_HOSTS`]), the whole files
/// and directories of `fs_whole_files`, `fs_whole_paths`, `fs_write_bytes`, `fs_tree`, `fs_dirents`,
/// `fs_empty_path`, `fs_nul_path`, `fs_stat_mode_portable`, `fs_stat_owner_portable`,
/// `fs_directory_errors` and `fs_directory_separator_errors`
/// (wasi-libc's calls too, std/fs/fd/wasi.velt), two ephemeron caches, whose trials call
/// between std's weak core and the compiler's glue, and `stdout_lone_surrogates` (std's writer is
/// WASI's too).
pub const WASI_STD: &[&str] = &[
    // The executor in Velt on WASI (#3905): `AbortSignal.timeout` on std's signals, and the
    // program's end with their timers left.
    "abort_signal_timeout_dropped",
    "abort_signal_timeout_wait",
    "bytes_search",
    // `catchPanic` with nothing guarding (no catch on wasm32): an async body starts before
    // `afterFirstRun`, in Node's order.
    "catch_panic_body_order",
    // ... and as the elements of a combinator: the bodies' steps interleave, in Node's order.
    "catch_panic_join_order",
    "clock_reads",
    "crypto",
    "crypto_random_int",
    // Module blocks after the first: std calls their `init` through its address with the C
    // signature of compiled code (#3905).
    "events_dispatch",
    "fs_copy_mode",
    // Whole files and directories over wasi-libc (std/fs/fd/wasi.velt), with Node's errors.
    "fs_directory_errors",
    "fs_directory_separator_errors",
    "fs_dirents",
    "fs_empty_path",
    "fs_links_errors",
    "fs_mapped_copy_targets",
    "fs_mapped_counted_portable",
    "fs_mapped_file_getters",
    "fs_mapped_file_portable",
    "fs_nul_path",
    "fs_rename_copy",
    "fs_stat_mode_portable",
    "fs_stat_owner_portable",
    "fs_symlinks",
    "fs_tree",
    "fs_whole_files",
    "fs_whole_paths",
    "fs_write_bytes",
    "half_dot",
    "half_dot_bf16_lengths",
    "half_dot_bf16_lengths_short",
    "half_dot_lengths",
    "half_dot_lengths_short",
    // velt/net on WASI fails without the runtime's leaves, whose `cx` std's executor lacks (#3920).
    "net_connect_fails",
    "process_chdir_symlinks",
    "process_env_cwd_portable",
    // Whether a descriptor is a terminal: wasi-libc's `isatty` (std/process/tty_posix.velt).
    "process_isatty",
    "random",
    "simd_aes",
    "simd_any",
    "simd_dot",
    "simd_dot_i8_lengths",
    "simd_dot_i8_lengths_short",
    "simd_floats",
    "simd_generic",
    "simd_half_arith",
    "simd_half_convert",
    "simd_half_dot",
    "simd_half_fits_pair",
    "simd_half_index_range",
    "simd_half_lane_range",
    "simd_half_load_range",
    "simd_half_narrow_nan",
    "simd_half_sweep",
    "simd_half_fma",
    "simd_half_types",
    "simd_ints",
    "simd_lane_range",
    "simd_load_range",
    "simd_mul_add",
    "simd_names",
    "simd_positions",
    "simd_sha",
    "simd_shuffle",
    "simd_store_range",
    "simd_values",
    // std's writer under WASI (#2196 F1): one U+FFFD per lone surrogate, on stdout and stderr.
    "stdout_lone_surrogates",
    "typed_arrays_basic",
    "typed_arrays_edges",
    "utf8_valid",
    "uuid",
    // The weak core in std calls trace glue, which calls the core's `visit` back: an indirect
    // call whose signature must match on wasm32 (#3145).
    "weakmap_ephemeron",
    "weakmap_nested",
];

/// The ones of [`WASI_STD`] left out where the host is Windows: wasmtime's `path_symlink` there
/// picks a file or a directory link by the target's metadata relative to the preopen, not the
/// link's directory, so a relative target next to the link (`symlink("a.txt", "dir/link")`) and a
/// dangling one are `ENOENT`, and one existing at the preopen's root is linked as given.
pub const WASI_STD_NOT_ON_WINDOWS_HOSTS: &[&str] =
    &["fs_links_errors", "fs_symlinks", "process_chdir_symlinks"];
