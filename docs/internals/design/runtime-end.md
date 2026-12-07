# The end of the Rust runtime

Status: proposed. Issue: [#2196](https://github.com/velt-lang/velt/issues/2196).

## Summary

The other tracks of #2196 each move one area of `crates/velt_rt` into std. What none of them owns
is what is left once those areas have moved:
- the process entry (the C `main`, `velt_rt_start`, the start and end of a run);
- the process statics table (`velt_rt_statics`);
- the two packages that rebuild velt_rt's sources: `velt_rt_host`, the runtime inside `velt` for
  `velt dev`, and `velt_rt_shared`, the shared library debug builds link;
- what WebAssembly keeps of `velt_rt_wasm`.

This note lists what is left in each crate, symbol by symbol with its callers, and the track that
removes each one. It then designs the last part: the entry and statics in std, what an executable
and the `velt dev` JIT link once no `velt_rt` exists, and what WebAssembly keeps.

The end state:
- An executable links the program's object, std's prebuilt objects, mimalloc and the system's C
  library. Its `main` is a small generated object that calls std's start function.
- `velt dev` loads std's prebuilt objects as one shared library, as it loads the prebuilt hook
  modules ([#4279](https://github.com/velt-lang/velt/issues/4279)). That library and the JIT
  program call the mimalloc linked into `velt`.
- No `velt_rt_*` symbol is left, and the workspace has no `velt_rt`, `velt_rt_host` or
  `velt_rt_shared` package.

## What is left

Counted on `main` from the sources: each `#[no_mangle] extern "C"` function, which is how
`crates/velt_rt/build.rs` builds the JIT's symbol table. Test files are left out. "Callers" are the
places outside the defining crate that name the symbol: the crates that emit or declare calls, and
the std files that declare or call it.

### `velt_rt`: 57 exported functions

| Area | Symbols | Callers | Leaves with |
|---|---|---|---|
| Output | `velt_rt_stdout_write_bytes`, `velt_rt_write_str`, `velt_rt_write_bool`, `velt_rt_write_byte`, `velt_rt_flush` | velt_vir (`write_*`); std: `process/stdout.velt`, `process/rt.velt`, and the `velt_rt_write_str` and `velt_rt_flush` calls of about 20 others (`lang/hooks/unwind.velt`, `heap.velt`, `sched_exit.velt`, …) | the stdout writer in std ([#3930](https://github.com/velt-lang/velt/issues/3930), [#3950](https://github.com/velt-lang/velt/issues/3950), [#3951](https://github.com/velt-lang/velt/issues/3951)) |
| Latch and shared promises | `velt_rt_latch_new`, `_free`, `_open`, `_wait`, `velt_rt_fut_id`, `velt_rt_fut_share` | velt_vir, velt_common; std: `lang/hooks/sched*.velt`, `lang/promise/block.velt`, `prelude/async_generator.velt`, `sync/output.velt` | G1 ([#4048](https://github.com/velt-lang/velt/issues/4048)), J ([#4059](https://github.com/velt-lang/velt/issues/4059), [#4060](https://github.com/velt-lang/velt/issues/4060)) |
| Top-level await's mark, cell checks | `velt_rt_tla_at`, `velt_rt_cell_new`, `_use`, `_give`, `_copy`, `_free` | velt_vir (lowering's cell checks), velt_sema; std: `lang/hooks/sched_cells.velt`, `process.velt`, `sched_end.velt` | G2 ([#4067](https://github.com/velt-lang/velt/issues/4067)) |
| Live views | `velt_rt_view_get`, `_put`, `_remove`, `velt_rt_array_view_get`, `_put`, `_remove`, `_cold` | velt_vir | D3 ([#4027](https://github.com/velt-lang/velt/issues/4027)) |
| Panic and throw location | `velt_rt_exit`; on WebAssembly velt_rt_wasm's `velt_rt_set_throw_loc` and `velt_rt_throw_loc` | velt_codegen_cl (`velt_rt_exit`); std: `velt_rt_exit` in 15 files (`lang/hooks/unwind*.velt`, `sched_exit.velt`, `panic.velt`, …), the slot in `lang/hooks/thrown_at_wasm.velt` | I2 ([#4134](https://github.com/velt-lang/velt/issues/4134)) and I1 ([#4260](https://github.com/velt-lang/velt/pull/4260)) done; the WebAssembly slot goes with velt_rt_wasm's executor ([#3905](https://github.com/velt-lang/velt/issues/3905)); `velt_rt_exit` itself stays for M3 (below) |
| Strings | `velt_rt_str_concat`, `_append`, `_join`, `_from_bool`, `_clone`, `_own`, `_drop`, `_cmp`, `velt_rt_str_byte_slice` | velt_vir, velt_opt, velt_codegen_llvm (inline fast paths of `concat`, `drop`, `cmp`, `byte_slice`); std: `prelude/array_join.velt`, `prelude/compare.velt`, `lang/string/case*.velt`, and `velt_rt_str_byte_slice` in 22 files | K: S3, S4, S5 ([string-core.md](string-core.md)) |
| The builder | `velt_rt_strbuf_new`, `_adopt`, `_commit`, `_push_str`, `_push_bytes`, `_push_words`, `_push_u8s`, `_push_bool`, `_push_byte`, `_push_inspect_str`, `_push_inspect_key`, `_finish`, `_drop` | velt_vir, velt_opt, velt_sema (`_push_words`); std: 31 files that build text (JSON, case, regex, `StringBuilder`, inspect) | K: S2 with S4 |
| Memory | `velt_rt_alloc`, `velt_rt_realloc`, `velt_rt_free` | velt_vir, velt_opt (`heap_calls` makes release builds call std's `lang/hooks/heap.velt`), velt_codegen_llvm (allocator attributes), velt_sema, veltc (`driver/heap_hooks.rs`) | L |
| Entry and statics | `velt_rt_start`, `velt_rt_statics` | `velt_rt_start`: velt_codegen_cl (`entry.rs`, the entry object of shared-runtime builds). `velt_rt_statics`: velt_vir (`lower/rt.rs`, `static_atomic.rs`: `velt_main`'s first call), veltc, velt_common; std: `lang/hooks/process_statics.velt` | M2, M3 below |

The stdout writer, G1 and J remove 11 of these together. G2, D3, I, K and L remove 44 more. That
leaves `velt_rt_start` and `velt_rt_statics`, which are this note's.

On `main` at `03fde750`, 35 are left: the output, the latch and shared promises, top-level await's
mark and the cell checks have gone. `velt_rt_exit` is still exported, though I is done: it runs the
string counters' report and the debug allocator's quarantine check before `exit`. Once those are
std's (K S4, L), what is left is `exit(code)`, and M3 replaces it with std's `processExit(code)`
next to `processMain`. Since L's B1 a linked program's report and check are std's
(std/lang/hooks/heap_check.velt, whose `heapExit` takes the place of every `velt_rt_exit` call in
a build that links a debug runtime); `velt_rt_exit` reports only for the JIT, whose allocations are
still the runtime's.

Besides its exports, velt_rt holds what no other track names:

| Piece | Where | What uses it |
|---|---|---|
| The C `main` | `entry.rs` (not in `velt_rt_host` and `velt_rt_shared` builds) | the platform's start-up code of every executable linked against the static runtime |
| A run's start and end | `entry.rs` `init`, `finish`, `run_main` | `main`, `velt_rt_start`, and veltc's `dev/host.rs` (`velt_rt_host::entry::run_main`) |
| The Rust panic hook | `panic.rs` `install_hook` | `init`: reports a panic of the runtime's Rust as `panic: <msg>`, exit 101 |
| `SIGPIPE` ignored | `entry.rs` `ignore_sigpipe` | `init`, on Unix |
| The global allocator | `lib.rs`: mimalloc, or `debug_alloc::DebugAlloc` over it in a debug runtime | every Rust allocation of the runtime and, in `velt_rt_host`, of `velt` itself: veltc names no `#[global_allocator]` of its own |
| The debug runtime's marker | `build_profile.rs` `VELT_RT_DEBUG_BUILD` | velt_link `runtime_profile.rs`: warns when a release build links a debug runtime; `velt doctor` |
| The debug counters | `str/stats.rs`, `io/stats.rs` | `finish` (`VELT_RC_STATS`, the leak counters of the golden tests) |
| Rust futures | `task/leaf.rs`, `task/waker.rs` | `leaf.rs`: the latch (`task/latch.rs`, G1). `waker.rs`: `entry.rs`, the latch, and velt_rt_wasm's executor, which compiles it in by `#[path]` (velt_rt_wasm has its own `leaf.rs`) |
| Old ABI layouts | `handle.rs`, `result.rs`, `bytes.rs`, `str_array.rs`, `freed.rs`, `inspect.rs` | the string core and velt_rt_wasm; they leave with their last users (K, B2 [#3998](https://github.com/velt-lang/velt/issues/3998), the wasm executor) |
| The JIT's symbol table | `abi_symbols.rs`, generated by `build.rs` | veltc `dev/host.rs`, `DevSession::new` |

### `velt_rt_host` and `velt_rt_shared`

Neither has a source file of its own. Each builds `crates/velt_rt/src` again with a cfg (Cargo
features would be unified across the workspace and strip `main` from the static library):

- **`velt_rt_host`** is an rlib linked into `velt`. It gives `velt dev` the runtime the JIT program
  calls, through the symbol table `abi_symbols::symbol_table()`, which `velt_codegen_cl`'s
  `DevSession` registers. It also gives the start and end of a run (`entry::run_main`) and `velt`'s
  own global allocator. `velt` exports `velt_rt_*` dynamically (veltc `build.rs`: a dynamic list on
  Linux, an export list on macOS, nothing on Windows), so the shared library of prebuilt hook
  modules that `velt dev` loads (velt_link `hook_library.rs`) calls this same runtime.
- **`velt_rt_shared`** is a `cdylib` (`libvelt_rt_shared.so`, `.dylib`, `velt_rt_shared.dll`).
  Debug builds link it instead of the static runtime, which takes milliseconds instead of seconds
  (velt_link `shared.rs`). Since a shared library cannot leave `velt_main` undefined, the
  executable carries a generated `main` (velt_codegen_cl `entry.rs`) that calls `velt_rt_start`.

Both go when `crates/velt_rt/src` has nothing left to build.

### `velt_rt_wasm`: 143 exported functions of its own

`velt_rt_wasm` also compiles 13 of velt_rt's files in by `#[path]`: the string core, the builder,
memory, views, top-level await, statics, handles, results, byte arrays, inspect, `freed.rs` and
string arrays. Their exports leave with the native tracks above. Its own files:

| File | Exports | Leaves with |
|---|---:|---|
| `task/` (local 15, abort 8, spawn 7, mod 6, order 5, latch 4, identity 3, executor 3, all 3, race 2, shared, boxed, block_on 1 each) | 59 | the executor in Velt on WebAssembly ([#3905](https://github.com/velt-lang/velt/issues/3905)) |
| `shared.rs` (atomics, `Mutex` and `RwLock` words, lock modes; also `velt_rt_statics`) | 19 | C on WebAssembly ([#4079](https://github.com/velt-lang/velt/issues/4079)); the last with M2 |
| `fs/` | 20 | F2 ([#4095](https://github.com/velt-lang/velt/issues/4095)) |
| `panic.rs` (as velt_rt's, plus `velt_rt_catch_arm`, `_take`, `_settled`, `_message`, `_free`) | 11 | I |
| `net.rs` (TCP stubs that fail with `ENOTSUP` or `EBADF`) | 10 | none yet: std's `net` returns the same errors on wasm targets without a call (M5) |
| `io.rs` (as velt_rt's output, plus `velt_rt_isatty`) | 6 | F1 |
| `cell_owner.rs` | 5 | G2 |
| `host.rs` (`velt_rt_host_release`, `velt_rt_host_clone`; the glue's `velt_host_str_ptr`, `_str_len`, `_alloc`, `_str_new`, `_bytes_new`) | 7 | kept as std code: M5 |
| `host_turn.rs` (`velt_rt_host_main`, `velt_turn`, `velt_settle`), `host_promise.rs` (`velt_rt_host_promise`) | 4 | kept as std code: M5 |
| `entry.rs` (`__main_void` for WASI's `_start`, `velt_start` for the JS glue) | 2 | kept as std code: M5 |

velt_rt_wasm's Rust allocates through Rust's global allocator: dlmalloc (Rust's port) on
`wasm32-unknown-unknown`, and wasi-libc's `malloc` on `wasm32-wasip1`. Generated code on
`wasm32-wasip1` calls wasi-libc's `malloc` through std's heap hooks (`#heap-c`,
std/lang/hooks/heap_wasi.velt); on `wasm32-unknown-unknown` it still calls the runtime's
`velt_rt_alloc`. Track L moves the rest
([design](https://github.com/velt-lang/velt/issues/2196#issuecomment-7458225180)).


### Names that keep the prefix

Some names start with `velt_rt_` without being runtime symbols:
- std functions written in Velt that kept the extern's name (`velt_rt_child_spawn`,
  `velt_rt_tcp_listen`, `velt_rt_fs_open_read`, …);
- the backends' intrinsics `velt_rt_math_*` (`std/prelude/math.velt`);
- `velt_rt_module_state` and `velt_rt_module_block`, which lowering emits for WebAssembly until
  the executor in Velt takes them (#3905);
- the deleted-hook lists of velt_common `std_hooks/deleted.rs`.

M5 renames the std functions and intrinsics, so that a `velt_rt_` name always means a runtime
symbol until none is left.

## Design

### Process statics without a table

`velt_main` calls `velt_rt_statics(t)` before anything else. `t` is a read-only table with the
address of the function that releases the program's static atomics, and the address of std's
`STR_EPOCH` (velt_vir `static_atomic.rs`). The table exists because Rust code reads and writes
those words, and the shared runtime is linked before the program exists, so it cannot name them.

Once the string core (K) and the leak counters are std's, std reads `STR_EPOCH` directly: it is
std's own static. The release function is the program's: lowering generates it in `velt_main`'s
object, a program without static atomics has none, and a prebuilt object in the library `velt dev`
loads cannot resolve a symbol defined in JIT memory. So std never names it. `velt_main`'s first
call becomes a call of a std hook, `processStatics(release)`, which stores the function's address
(0 when the program has none) in a process static that `processMain` calls at exit. `Rt::Statics`
in lowering turns into that hook call; the table, `velt_rt_statics` and `statics.rs` go. Process
statics are then ordinary std static atomics (`std/lang/hooks/process_statics.velt`). A prebuilt
object that shares one with the program imports it as any object imports a symbol; the JIT is the
exception (below).

### Entry in std

Every native executable gets an entry object whose `main(argc, argv)` returns
`processMain(velt_main)`, a std hook of a new file `std/lang/hooks/process_main.velt`. The object
names only `main`, `velt_main` and `processMain`, so it is the same for every program of a target:
it is a cached object (and a shipped one in a toolchain), like std's prebuilt objects, not code
generated in each build. Shared-runtime builds get such an object already (velt_codegen_cl
`entry.rs`, which calls `velt_rt_start`). What `init` and `finish` do moves as follows:

| In velt_rt (`entry.rs`) | In std |
|---|---|
| `mem::configure()` (mimalloc options) | `processMain`'s first call: `mi_option_set_default` through `declare c` |
| the Rust panic hook | nothing: no Rust code is left to panic |
| `init_stdout()` | already std's with the stdout writer |
| `ignore_sigpipe()` | `signal(SIGPIPE, SIG_IGN)` through `declare c`, on Unix |
| `debug_alloc::claim_faults()`, `check_quarantine()` | the debug allocator in std (track L) |
| `stats::settle`, `freeze`, `report` (strings and output) | the counters in std (K S4, the stdout writer) |
| `statics_drop_at_exit()` | a call of the address `processStatics` stored |
| `flush_stdout()` | std's writer's flush |

`argc` and `argv` stay unused: std reads the arguments from the OS
(`std/process/args_read.velt`). `velt_rt_start`, the C `main` in Rust and `entry.rs` go.

`velt dev` starts its programs with `velt_rt_host::entry::run_main` until the JIT has the library
of the next section. From the entry's move on, the host calls `processMain` instead, compiled into
the JIT program the way #4279 compiles in a module the library lacks, and it passes the JIT's
`velt_main`. The JIT step then moves `processMain` into the library with the other modules.

### `velt dev` once `velt_rt_host` is gone

The JIT reaches prebuilt std code through a shared library
([#4279](https://github.com/velt-lang/velt/issues/4279)): the prebuilt objects are linked once
per cache key into a library that `velt dev` loads, and the JIT resolves the `velt_hook_*`
symbols the program calls through `dlsym`. Without `velt_rt_host`, that library is the whole
runtime:

1. **Every prebuilt module goes into the library**, not only the 9 that keep no state of the
   program's. The dynamic loader cannot see symbols defined in JIT memory, so neither the program
   nor `velt` can leave a process static to the JIT. On `main`, `velt` defines the process statics
   the library shares (veltc `dev/process_statics.rs`, `velt_process_*`), the JIT session takes
   them for the program's words, and the library imports them from `velt`; `dev/calls_out.rs`
   does the same for the hooks std's objects call out to. That keeps one word per process static
   across reloads, which load a new library, so M4 keeps it: the words of each module it moves
   into the library join veltc's list. A module's thread-locals are defined by the library, and
   the JIT program imports their addresses through `dlsym`, as it imports functions.
   Thread-locals in a library opened at run time use the general-dynamic model on all three OSes.
   The library of each cache key grows with the modules it holds; its size per key is reported
   next to #4279's.
2. **The allocator.** The JIT program, the library and `velt` must use one mimalloc, so a block
   allocated on one side can be freed on the other. veltc depends on the `mimalloc` crate and names
   it as `velt`'s global allocator: compiler code, not runtime. `velt` exports the mimalloc entry
   points std declares (`mi_malloc`, `mi_malloc_aligned`, `mi_realloc`, `mi_realloc_aligned`,
   `mi_free`, `mi_zalloc`, `mi_zalloc_aligned`, `mi_option_set_default`) instead of
   `velt_rt_*`. The JIT's symbol table is that list. The library leaves them undefined, as it
   leaves `velt_rt_*` undefined.
   Done ahead of M4 (track L): `velt dev`'s programs and the library's objects allocate through
   std's heap hooks; `velt` exports the `mi_*` functions next to `velt_rt_*` and the JIT's symbol
   table carries them (veltc `dev/process_statics.rs`). In a debug `velt` the JIT loads the
   checking variant (`debug-runtime`), whose modules Cranelift compiles into every program (about
   8% of a small program's start, measured by instructions; a release `velt` loads the plain
   variant and starts at or below what it did). M4 moves those modules into the library too.
3. **The C library.** The library's and the program's `declare c` calls of libc resolve against
   the libc `velt` already loads.
4. **The start.** The host looks up `processMain` (a `velt_hook_*` symbol of the library), and
   calls it with the JIT's `velt_main`.
5. **When the library is missing.** No linker, or a library that doesn't load: the modules are
   compiled into the JIT program, as #4279 does for its modules. That is never an error.
6. **Windows.** `velt.exe` exports nothing, so a library cannot call into it. Windows compiles the
   modules in until `velt.exe` exports what the library needs
   ([#4281](https://github.com/velt-lang/velt/issues/4281): a module-definition file from veltc
   `build.rs`, `velt.lib` shipped, `lld-link /DLL`, `LoadLibraryExW`). That file lists what
   `velt` exports at the time: `velt_rt_*` before the JIT step, the mimalloc entry points after.
   The JIT step itself is built and measured on Linux and macOS.

`velt dev`'s programs in a debug `velt` use std's checking allocator (`VELT_RT_DEBUG_ALLOC`,
`VELT_RC_STATS`), as linked programs do; `velt_rt_host`'s own Rust leaves it out.

### Debug builds once `velt_rt_shared` is gone

A debug build links the program's object, the entry object, std's prebuilt objects and mimalloc,
all statically: there is no shared runtime library, and no `-rpath`, DLL copy or install name.
velt_link's `shared.rs` goes. `velt_rt_shared` saves a static link of the whole Rust runtime,
seconds, and that runtime (with Rust's standard library inside) is what goes; std's prebuilt
objects are linked statically into every debug build already, and mimalloc is one C library.

The static link is judged by #2196's rule for build cost: hello, a medium program and app10k;
check, debug and release; instructions with a fresh `VELT_HOME`, within 3 percent, and binary
size. Cachegrind does not follow the linker, so the link step is also timed by wall clock,
interleaved, best of N, on Linux, macOS and Windows. A link that misses the rule is profiled
before a shared library comes back.

### mimalloc without velt_rt

`libmimalloc-sys` builds mimalloc from C as part of velt_rt's Cargo build. Without velt_rt, a
build script compiles it: `libmimalloc-sys`'s own, which veltc gets once it names mimalloc as
`velt`'s allocator, or a small non-runtime crate whose build script only compiles C. Either way
`cargo build --workspace` alone gives a checkout a working `velt run`, and mimalloc is compiled
once per Cargo build, never per Velt build. The library goes where velt_link finds the runtime
library today (`find_runtime_lib`, `$VELT_RT_LIB`), as `libmimalloc.a` (`mimalloc.lib` on
Windows); the packaging scripts build it for the toolchain's cross targets. `velt` and programs
use one pinned mimalloc version.

The debug runtime's marker (`VELT_RT_DEBUG_BUILD`) goes with velt_rt, and so does velt_link's
check that a release build links no debug runtime: the cache key of a prebuilt std object names
the profile that links it (veltc `std_cache/key.rs`), so a release build never gets a debug one.

### What WebAssembly keeps

No Rust crate. The JS host's boundary becomes std code:
- the entry: `__main_void` for WASI's `_start`, and `velt_start` for the glue;
- the turns: `velt_turn`, `velt_settle`, and `velt_rt_host_main`, which a std function replaces;
- host promises;
- the conversions the glue calls: `velt_host_str_ptr`, `velt_host_str_len`, `velt_host_alloc`,
  `velt_host_str_new`, `velt_host_bytes_new`.

These are std hooks with a fixed export name: velt_common's `std_hooks.rs` contract table names
the symbol each is exported under, and lowering emits the unmangled wrapper for WebAssembly
targets. They are not the public `@export` of c-ffi.md, which refuses names starting with
`velt_` or `__` and module state reachable from an export, and the turns reach the executor's
state. The boundary's code is built as a prebuilt wasm32 object, the mechanism of the executor's
prebuilt object ([#4132](https://github.com/velt-lang/velt/issues/4132)), not a second one.

The allocator is track L's: C dlmalloc, wasi-libc's on `wasm32-wasip1` and the same built for
`wasm32-unknown-unknown` when the toolchain is built, shipped like the prebuilt wasm objects. The
executor and the OS side are std's (#3905, F1, F2), and the TCP stubs become std's `net`
returning `ENOTSUP` without a call.

### `velt_text`

The compiler uses one function of `velt_text`: `fmt::push_f64` (velt_syntax `js_number.rs`). Its
other parts (`wtf8.rs`, the integer and boolean printers) have only runtime users. `push_f64` (with
`whole`) moves into velt_syntax next to `js_number.rs`, and the `velt_text` crate goes in M5, or
earlier once the string core removes its last runtime user.

## Order

Each step deletes its symbols with their rows in `docs/internals/contracts/rt_abi*.md`,
`crates/velt_rt/tests/std_externs.rs`, `crates/velt_common/tests/runtime_exports.txt` and
velt_rt_wasm. Each is judged by the rows below, by cachegrind instructions against its base
within 3 percent, and by #2196's build-cost rule (hello, a medium program and app10k; check,
debug and release; within 3 percent).

| Step | Needs | Deletes | Rows |
|---|---|---|---|
| M1 the thread yield | nothing | `velt_rt_thread_yield` (both crates): std calls `sched_yield` (POSIX) or `SwitchToThread` (Windows) through `declare c`, and nothing on WebAssembly's one thread | the contended lock benchmarks that reach `std/sync/backoff.velt` (bench/concurrent_map, bench/atomics, with `VELT_THREADS` above 1: at 1 they spin), on Linux; on Windows wall clock, interleaved. `cargo test -p veltc --test c_headers` checks the new C declarations |
| M2 statics without a table | K S4 to its end: step 3b (velt_rt's builder grows adopted strings and bumps the epoch through the table's pointer), S3a (`own`, `join`, `from_bool`), and `str/stats.rs`'s `settle`, `freeze` and `report` in std (`finish` calls the release only under them) | `velt_rt_statics` (both crates), `statics.rs`; `Rt::Statics` becomes the `processStatics` hook call | the position-cache rows (`STR_EPOCH`'s readers) and the exit path under `VELT_RC_STATS`; the leak-counter goldens for correctness |
| M3 entry in std | the stdout writer, I, L (B1: the quarantine check and the guard in std), M2 | `main`, `velt_rt_start`, `entry.rs` (with `run_main`), the panic hook, `velt_rt_exit` (std's `processExit`); every executable gets the entry object; `velt dev` calls `processMain` compiled into the program | hello's run instructions (start and exit), executable size, build cost of hello and app10k (debug and release), and the start of `velt dev` |
| M4 the JIT on its library | M3, every prebuilt module's statics defined by the library | `velt_rt_host`, `abi_symbols.rs`, `build.rs`'s table; `velt` exports mimalloc | the start of `velt dev` cold and warm and one reload, for hello and app10k, on Linux and macOS, against compiling the modules in; the library's size per key |
| M5 the crates | every track, M1 to M4, the wasm executor, F1, F2 | `velt_rt`, `velt_rt_shared`, `velt_text`, velt_link `shared.rs` and `runtime_profile.rs`, `velt_rt_wasm` (its boundary to std); the `velt_rt_` names left in std | the link time of debug builds of hello and app10k on three OSes (wall clock, best of N, interleaved), `velt`'s binary size and the toolchain's size on disk, against the shared runtime |

M1 is done: `Backoff` yields through std's `#thread-yield` (std/sync/yield_*.velt).

## Alternatives considered

**Link std's prebuilt code into `velt` when the toolchain is built.** The JIT would need no
library, but `cargo build` cannot compile Velt code, so the toolchain build needs two stages, and
an edited `VELT_STD` would leave the linked code stale. It still needs the library for that case.

**Keep a shared runtime library for debug builds, made of std's prebuilt objects.** It would save
linking those objects into each debug build, but it brings back the library's install name, rpath
and DLL copy for a link of objects that debug builds already link statically.

**Keep a small Rust crate for WebAssembly's JS boundary.** The boundary is a few hundred lines of
conversions and turns, which std expresses as hooks with fixed export names. A Rust crate would
keep a second toolchain in the wasm build for those few hundred lines.

**Compile mimalloc in a `cargo xtask` step.** A plain `cargo build` would then give a checkout no
allocator to link, and `velt run` would fail until the step runs; or velt_link would compile C in
each build. A build script keeps both out.

**An allocator in Velt over `memory.grow` for `wasm32-unknown-unknown`.** It needs no C toolchain
for wasm, but it is new code that must match dlmalloc's speed; track L takes it only if its
measurements show a reason.
