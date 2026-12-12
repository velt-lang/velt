//! The runtime externs ported to std whose Rust is gone (split from `std_hooks` for size).

/// The runtime externs whose job moved to std and whose Rust was deleted (#2196's port tracker: an
/// entry here is a finished port): hooks took over the externs of [`Hook::replaces`](crate::std_hooks::Hook::replaces), which keep
/// their place there as the record of what the hook replaced, and ordinary std code the ones only
/// std called, which no hook replaces. `velt_common`'s test `hook_replaces.rs` checks that every
/// replaced extern is defined by `velt_rt_wasm` unless it is listed here, and that one listed here is
/// defined nowhere and named by no compiler source, runtime or std file.
pub const DELETED: &[&str] = &[
    // #2196 9c: the module lock around a callback (std/lang/hooks/sched_module.velt `withStart`,
    // `withEnd`), with the rest of the runtime's module lock.
    "velt_rt_module_with",
    "velt_rt_module_with_end",
    // #3222 step 3: the CPU check and the flags of crates/velt_rt/src/cpu.rs, now std's
    // (std/lang/hooks/cpu.velt, std/lang/cpu).
    "velt_rt_check_cpu",
    // #2196: byte arrays made and copied (std/lang/bytes/raw.velt), which only std called;
    // `Buffer.alloc` is the `arrayZeroed` intrinsic (track K S1).
    "velt_rt_bytes_zeroed",
    "velt_rt_bytes_uninit",
    "velt_rt_bytes_set",
    "velt_rt_bytes_copy",
    "velt_rt_bytes_copy_within",
    "velt_rt_bytes_slice",
    // #2196: a byte range as a string (the `bytes_range_text` hook, std/lang/bytes/range_text.velt).
    "velt_rt_bytes_range_to_str",
    "velt_rt_bytes_range_to_str_lossy",
    // #2196: a string's UTF-8 bytes (std/lang/bytes/encodings.velt) and bytes as a string, strictly
    // (std/lang/bytes/utf8_text.velt), which only std called.
    "velt_rt_bytes_from_str",
    "velt_rt_bytes_to_str",
    // #2196: a string's well-formedness (std/lang/string/well_formed.velt), which only std called.
    "velt_rt_str_is_well_formed",
    // #2196 track K S4: a string's copy and drop (the `str_clone` and `str_drop` hooks,
    // std/lang/hooks/str_core.velt).
    "velt_rt_str_clone",
    "velt_rt_str_drop",
    // #2196 track K S4 step 2: `s += t` and `a + b` (the `str_append` and `str_concat` hooks,
    // std/lang/string/append.velt).
    "velt_rt_str_append",
    "velt_rt_str_concat",
    // #2196 track K S4 step 3: lowering's builder is std's (the `strbuf_*` and `str_push_*`
    // hooks, std/lang/string/builder.velt): the words of short ASCII text, and a boolean's text,
    // which lowering pushes as a literal.
    "velt_rt_strbuf_push_words",
    "velt_rt_strbuf_push_bool",
    // #2196 track K S4 step 3b: std's own builder calls are std's builder (builder.velt,
    // builder_push.velt, append.velt).
    "velt_rt_strbuf_new",
    "velt_rt_strbuf_adopt",
    "velt_rt_strbuf_commit",
    "velt_rt_strbuf_push_str",
    "velt_rt_strbuf_push_bytes",
    "velt_rt_strbuf_push_u8s",
    "velt_rt_strbuf_push_byte",
    "velt_rt_strbuf_finish",
    "velt_rt_strbuf_drop",
    // #2196 track K: a string that owns its bytes (std/lang/string/owned.velt `ownedText`), which
    // only std called.
    "velt_rt_str_own",
    // #2196: a string's `==` and its hash as a key (the `str_equals` and `str_hash` hooks,
    // std/lang/hooks/str_key.velt).
    "velt_rt_str_eq",
    "velt_rt_str_hash",
    // #2196: a string's order (the `str_compare` hook, std/lang/hooks/str_order.velt).
    "velt_rt_str_cmp",
    // #2196: a boolean's text and `Array<string>.join` (the `bool_text` hook,
    // std/lang/hooks/string.velt; the `string_join` hook, std/lang/string/join.velt).
    "velt_rt_str_from_bool",
    "velt_rt_str_join",
    // #2196: `Number(s)` of a string held as `any` (the `str_to_number` hook,
    // std/lang/hooks/string_number.velt), and deep equality's cycle guard (the `deep_eq_enter` and
    // `deep_eq_leave` hooks, std/lang/hooks/deep_eq.velt).
    "velt_rt_str_to_number",
    "velt_rt_deep_eq_enter",
    "velt_rt_deep_eq_leave",
    // #2196: standard input (std/process/stdin_buffer.velt over `#stdin-sys`), which only std
    // called.
    "velt_rt_stdin_read_line_sync",
    "velt_rt_stdin_read_all_sync",
    "velt_rt_stdin_read_all_bytes_sync",
    // #2196: `Date.now()` and `performance.now()` (the `date_now` and `perf_now` hooks,
    // std/lang/hooks/clock.velt over `#clock`).
    "velt_rt_perf_now",
    "velt_rt_date_now",
    // #3145: the weak core (std/lang/hooks/weak*.velt): lowering's weak hooks, and the drops
    // std's `WeakMap`, `WeakSet` and `WeakRef` call.
    "velt_rt_weak_release",
    "velt_rt_weakmap_new",
    "velt_rt_weakmap_set",
    "velt_rt_weakmap_set_traced",
    "velt_rt_weakmap_get",
    "velt_rt_weakmap_has",
    "velt_rt_weakmap_delete",
    "velt_rt_weakmap_drop",
    "velt_rt_weakref_new",
    "velt_rt_weakref_new_with",
    "velt_rt_weakref_word",
    "velt_rt_weakref_deref",
    "velt_rt_weakref_drop",
    // #3584: the transfer map (std/lang/hooks/transfer.velt): lowering's transfer hooks, and std's
    // catch (std/task/unwind.velt).
    "velt_rt_xfer_begin",
    "velt_rt_xfer_keep_begin",
    "velt_rt_xfer_share_begin",
    "velt_rt_xfer_keeps",
    "velt_rt_xfer_end",
    "velt_rt_xfer_find",
    "velt_rt_xfer_record",
    "velt_rt_xfer_defer",
    "velt_rt_xfer_suspend",
    "velt_rt_xfer_resume",
    // #2196: velt/os's facts (std/os/sys_*.velt over the C library and Win32, the build's
    // `x64`/`arm64` condition for the architecture), which only std called.
    "velt_rt_os_platform",
    "velt_rt_os_arch",
    "velt_rt_os_cpu_count",
    "velt_rt_os_tmpdir",
    "velt_rt_os_hostname",
    // #2196: the local time zone's offset (`#localtime`: std/time/localtime_posix.velt over
    // `localtime_r`, localtime_win32.velt over Win32's time-zone functions, UTC on WebAssembly),
    // which only std called.
    "velt_rt_local_offset_minutes",
    // #2197: integers as text (std/lang/hooks/number_text, velt/lang/number/integer).
    "velt_rt_str_from_i64",
    "velt_rt_str_from_u64",
    "velt_rt_strbuf_push_i64",
    "velt_rt_strbuf_push_u64",
    // #2196, only std called them: error-code names (std/native/error).
    "velt_rt_err_code_name",
    // #2196: the generator (std/lang/random/wyrand), which only std called, so no hook replaces it.
    "velt_rt_prng_f64",
    "velt_rt_prng_range",
    // #2816: `charCodeAt` past an ASCII string (the `string_char_code_at` hook,
    // std/lang/string/positions.velt).
    "velt_rt_str_char_code_at",
    // #2816: `slice`, `substring`, `charAt` and `at` past an ASCII string (the `string_slice`
    // hook, std/lang/string/positions.velt).
    "velt_rt_str_slice",
    // #2196: `**` on floats (std/lang/math/pow, #1676).
    "velt_rt_pow_f64",
    // #2196: `**` on integers (std/lang/hooks/pow_int).
    "velt_rt_pow_i64",
    // #2196: collation (std/lang/string/collate).
    "velt_rt_str_locale_compare",
    // #2196: FNV-1a (std/hash/fnv), which only std called, so no hook replaces it.
    "velt_rt_fnv1a64_str",
    "velt_rt_fnv1a64_bytes",
    // #2196: polling and dropping a heap future, which compiled code (velt_vir
    // `lower/raw_memory.rs`) and std (`futPoll`, `futDrop`) do through its header, inline.
    "velt_rt_fut_poll",
    "velt_rt_fut_drop",
    // #2197: `console.log` of an integer (std/lang/hooks/number_text).
    "velt_rt_write_i64",
    "velt_rt_write_u64",
    // #2196: HTML escaping (std/text/html), which only std called, so no hook replaces it.
    "velt_rt_html_escape",
    "velt_rt_jsx_escape",
    // #2649: velt/sync's channel (std/sync/channel.velt), and the process-wide slots built on it
    // (velt/net's topics and HTTP/2 sessions keep a static atomic now), which only std called.
    "velt_rt_chan_new",
    "velt_rt_chan_close",
    "velt_rt_chan_closed",
    "velt_rt_chan_len",
    "velt_rt_chan_send",
    "velt_rt_chan_try_send",
    "velt_rt_chan_receive",
    "velt_rt_chan_try_receive",
    "velt_rt_global_lock",
    "velt_rt_global_unlock",
    "velt_rt_global_chan",
    // #1967: the cycles and the `... n more items` of what `console.log` prints
    // (std/lang/hooks/inspect_cycles).
    "velt_rt_strbuf_inspect_enter",
    "velt_rt_strbuf_inspect_leave",
    "velt_rt_strbuf_inspect_circular",
    "velt_rt_strbuf_inspect_more",
    // #3029: `AbortSignal.timeout`'s timer, one of Node's timers now (std/task/signal_timeout),
    // and its delay, which the abort message carries; only std called them.
    "velt_rt_signal_timeout",
    "velt_rt_signal_timeout_ms",
    // #2196: `toString(radix)` (std/lang/hooks/number, velt/lang/number/radix).
    "velt_rt_f64_to_radix",
    "velt_rt_i64_to_radix",
    "velt_rt_u64_to_radix",
    // #2196: `toExponential`, `toPrecision` and `toFixed`'s exact digits
    // (std/lang/hooks/number_digits, velt/lang/number/exact).
    "velt_rt_f64_to_exponential",
    "velt_rt_f64_to_precision",
    "velt_rt_f64_to_fixed",
    // #2196: `parseInt` (velt/lang/number/parse_int), which only std called.
    "velt_rt_parse_int",
    // #2196: the decimals of `parseFloat` past 64 bits (std/lang/hooks/number_parse).
    "velt_rt_parse_float",
    // #2198: the string methods in Velt (std/lang/string/trim, fill, split, replace) and the code
    // points of `for (const c of s)` (std/lang/hooks/string).
    "velt_rt_str_trim",
    "velt_rt_str_trim_start",
    "velt_rt_str_trim_end",
    "velt_rt_str_repeat",
    "velt_rt_str_pad_start",
    "velt_rt_str_pad_end",
    "velt_rt_str_split",
    "velt_rt_str_replace",
    "velt_rt_str_replace_all",
    "velt_rt_str_code_points",
    // #2196: floats as text (std/lang/hooks/number_text, number_write, number_shortest,
    // velt/lang/number/format); `JSON.stringify`'s float literals are the compiler's text, and
    // the JSON writers' floats std's.
    "velt_rt_str_from_f64",
    "velt_rt_strbuf_push_f64",
    "velt_rt_strbuf_push_inspect_f64",
    "velt_rt_strbuf_push_json_f64",
    "velt_rt_write_f64",
    "velt_rt_bytes_put_f64",
    // #3530: JSON string escaping, std's (std/encoding/json/writer.velt).
    "velt_rt_strbuf_push_json_str",
    // #2196: bounded drop nesting (std/lang/hooks/drop_queue.velt): its state word is a std
    // `ThreadLocal` that compiled code reads and writes inline, and the queue std's.
    "velt_rt_drop_state",
    "velt_rt_drop_queue",
    "velt_rt_drop_drain",
    // #2196: the debug cell check's entries, empty in both runtimes since the executor in Velt
    // checks cells (std/lang/hooks/sched_cells.velt); a program without the executor reports none.
    "velt_rt_cell_new",
    "velt_rt_cell_use",
    "velt_rt_cell_give",
    "velt_rt_cell_copy",
    "velt_rt_cell_free",
    // #2196: the properties of function values and the identities of declared functions
    // (std/lang/hooks/fn_props.velt).
    "velt_rt_fnprop_get",
    "velt_rt_fnprop_set",
    "velt_rt_fnprop_delete",
    "velt_rt_fnprop_len",
    "velt_rt_fnprop_key",
    "velt_rt_fnprop_identity",
    "velt_rt_fnprop_identity_of",
    // #2196: `console.log`'s line breaking (std/lang/hooks/inspect_layout*.velt), with the pieces
    // a custom inspect writes and the builder's length, which only std's `%s` and `JsonValue`
    // printing still called.
    "velt_rt_strbuf_inspect_layout",
    "velt_rt_strbuf_inspect_begin",
    "velt_rt_strbuf_inspect_atom",
    "velt_rt_strbuf_len",
    // #2196: the command-line arguments and Node's `process.argv`, std's
    // (std/process/args_read.velt, each OS's reader in `#args-sys`), with the runtime's capture of
    // `main`'s `argv`.
    "velt_rt_process_args",
    "velt_rt_process_node_argv",
    // #2196: `toUpperCase` and `toLowerCase` of text that is not ASCII
    // (std/lang/string/case_wide.velt over generated tables).
    "velt_rt_str_to_upper",
    "velt_rt_str_to_lower",
    // #2196 track K S5a: the string of one UTF-16 code unit, always inline
    // (std/lang/string/unit_string.velt), which only std called.
    "velt_rt_str_from_char_code",
    // #2196 track K S5b: a byte range of a string as a string, shared or copied
    // (std/lang/string/byte_slice.velt `byteSlice`), which only std called.
    "velt_rt_str_byte_slice",
    // #2196: a WebAssembly build's environment variables and working directory, std's
    // (std/process/env_wasi.velt and cwd_wasi.velt over wasi-libc, env_js.velt over the JS host's
    // `velt:env` and cwd_js.velt), and `process.memoryUsage()`'s figures, the linear memory's
    // size through WebAssembly's `memory.size` (std/process/memory_wasm.velt, velt_vir `wasm`).
    "velt_rt_env_get",
    "velt_rt_env_set",
    "velt_rt_env_remove",
    "velt_rt_env_all",
    "velt_rt_process_cwd",
    "velt_rt_process_chdir",
    "velt_rt_memory_rss",
    "velt_rt_memory_heap",
    // #2196: a string and an object key quoted as Node's `util.inspect` writes them inside a
    // container (std/lang/hooks/inspect.velt `inspectStr`, `inspectKey`).
    "velt_rt_strbuf_push_inspect_str",
    "velt_rt_strbuf_push_inspect_key",
    // #2196: the table of live views of objects and arrays (std/lang/hooks/views.velt).
    "velt_rt_view_get",
    "velt_rt_view_put",
    "velt_rt_view_remove",
    "velt_rt_array_view_get",
    "velt_rt_array_view_put",
    "velt_rt_array_view_remove",
    "velt_rt_array_view_cold",
    // #2196: a `Mutex`'s waiting (std/lang/hooks/mutex_slow.velt), and the lock word's
    // initialization, which lowering does.
    "velt_rt_mutex_init",
    "velt_rt_mutex_lock_slow",
    "velt_rt_mutex_unlock_slow",
    // #2196 M1: the thread yield of `velt/sync`'s `Backoff` (std's `#thread-yield`,
    // std/sync/yield_*.velt), which only std called.
    "velt_rt_thread_yield",
    // #4079: WebAssembly's copies of a `Mutex`'s lock and an `RwLock`'s reads, writes and read
    // mode, which are std's on every target (std/lang/hooks/mutex.velt, mutex_slow.velt,
    // rw_read.velt, rw_write.velt, read_mode.velt).
    "velt_rt_mutex_lock",
    "velt_rt_mutex_lock_checked",
    "velt_rt_mutex_unlock",
    "velt_rt_rwlock_init",
    "velt_rt_rwlock_read",
    "velt_rt_rwlock_read_unlock",
    "velt_rt_rwlock_write",
    "velt_rt_rwlock_write_unlock",
    "velt_rt_lk_mode",
    "velt_rt_lk_write",
    "velt_rt_lk_leave",
    "velt_rt_lk_leave_to",
    "velt_rt_lk_keep_made",
    "velt_rt_lk_share_made",
    "velt_rt_lk_kept_again",
    "velt_rt_lk_kept_before",
    "velt_rt_free_after_reads",
    "velt_rt_xfer_keep_shared",
    // #2196: the end of a panic (std/lang/hooks/panic.velt `panicExit`); the runtime's own
    // failures end the same way from Rust.
    "velt_rt_panic",
    // #2196: the one report of an uncaught error (std/lang/hooks/uncaught.velt `uncaughtReport`)
    // and the location a test case starts without (`clearThrownAt`, which only std called).
    "velt_rt_uncaught_report",
    "velt_rt_clear_throw_loc",
    // #2196 R-W: velt_rt_wasm's slot of the last throw's location (std's `ThreadLocal` on every
    // target, std/lang/hooks/thrown_at.velt) and the top-level `await`'s mark, which lowering
    // gives the executor in Velt on every target (`schedTlaAt`).
    "velt_rt_set_throw_loc",
    "velt_rt_throw_loc",
    "velt_rt_tla_at",
    // #2196 R-W: whether a descriptor is a terminal on WebAssembly: wasi-libc's `isatty` under
    // WASI (std/process/tty_posix.velt), never under a JS host (std/process/tty_wasm.velt).
    "velt_rt_isatty",
    // #2196 M3a: the process's end is std's (std/lang/hooks/exit.velt `endProcess`), and a JS
    // host's stdout std's writer over the glue's `write` (std/lang/hooks/out_js.velt).
    "velt_rt_exit",
    "velt_rt_write_str",
    "velt_rt_write_bool",
    "velt_rt_write_byte",
    "velt_rt_flush",
    "velt_rt_stdout_write_bytes",
];
