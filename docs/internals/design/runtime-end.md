# The end of the Rust runtime

Status: proposed. Issue: [#2196](https://github.com/velt-lang/velt/issues/2196).

## Summary

The other tracks of #2196 each move one area of `crates/velt_rt` into std. What none of them owns
is what is left once those areas have moved:
- the process entry (the C `main`, `velt_rt_start`, the start and end of a run);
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

### `velt_rt`: 29 exported functions

Besides `main` and the debug runtime's marker `VELT_RT_DEBUG_BUILD` (below), on `main` at
`0bc2b4d1` (crates/velt_common/tests/runtime_exports.txt):

| Area | Symbols | Callers | Leaves with |
|---|---|---|---|
| Live views | `velt_rt_view_get`, `_put`, `_remove`, `velt_rt_array_view_get`, `_put`, `_remove`, `_cold` | velt_vir | D3 ([#4027](https://github.com/velt-lang/velt/issues/4027)) |
| Exit | `velt_rt_exit` | velt_codegen_cl; std: 16 files (`lang/hooks/heap.velt`, `panic.velt`, `module_blocks.velt`, `unwind*.velt`, `sched_exit.velt`, …) | M3 (below), once K S4 and L take the string counters' report and the quarantine check |
| Strings | `velt_rt_str_concat`, `_append`, `_clone`, `_own`, `_drop` | velt_vir, velt_opt, velt_codegen_cl and velt_codegen_llvm (inline fast paths of `concat` and `drop`), veltc; std: `_own` in `lang/hooks/panic.velt`, `lang/string/byte_slice.velt`, `case_out.velt` | K: S3, S4 ([string-core.md](string-core.md); #4358, #4392, #4512) |
| The builder | `velt_rt_strbuf_new`, `_adopt`, `_commit`, `_push_str`, `_push_bytes`, `_push_words`, `_push_u8s`, `_push_bool`, `_push_byte`, `_finish`, `_drop` | velt_vir, velt_opt, velt_sema (`_push_words`), veltc; std: about 24 files that build text (JSON, `lang/bytes/*`, inspect, number text) | K: S2 with S4 |
| Memory | `velt_rt_alloc`, `velt_rt_realloc`, `velt_rt_free` | velt_vir, velt_opt (`heap_calls` makes release builds call std's `lang/hooks/heap.velt`), velt_codegen_llvm (allocator attributes), velt_sema, veltc (`driver/heap_hooks.rs`) | L |
| Entry | `velt_rt_start` | velt_codegen_cl (`entry.rs`, the entry object of shared-runtime builds) | M3 below |

Gone since this note was first written (57 then): the output, the latch and shared promises,
top-level await's mark, the cell checks, `velt_rt_str_join`, `_from_bool`, `_cmp`,
`velt_rt_str_byte_slice` and the builder's inspect pushes. `velt_rt_exit` is still exported,
though I is done: it runs the string counters' report and the debug allocator's quarantine check
before `exit`. Once those are std's (K S4, L), what is left is `exit(code)`, and M3 replaces it
with std's `processExit(code)` next to `processMain`. The views go with D3, the strings and the
builder with K, memory with L; that leaves `velt_rt_exit` and `velt_rt_start`, which are this
note's (`velt_rt_statics` went with M2).

Since L's B1 a linked program's report and check are std's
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
| Old ABI layouts | `bytes.rs`, `freed.rs`, `str/mod.rs` (the string value's layout) | `mem.rs`'s array bound (`bytes.rs`), the debug allocator (`freed.rs`), velt_rt_wasm's output and `panic.rs` (`bytes.rs`, `str/mod.rs`); they leave with their last users (B2 [#3998](https://github.com/velt-lang/velt/issues/3998), velt_rt_wasm's own files below) |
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

### `velt_rt_wasm`: 8 exported functions of its own

`velt_rt_wasm` also compiles 4 of velt_rt's files in by `#[path]`: `bytes.rs` (byte arrays),
`freed.rs`, `mem.rs` (memory) and `str/mod.rs` (the string value's layout, which its output
reads). Their exports leave with the native tracks above. `HostRef`'s release
and clone and the exports the JS glue converts host functions' values with are std code
(std/host/rt.velt). The executor, files, sockets, cell checks and catching are std's on
WebAssembly too, and so are a `Mutex`'s and an `RwLock`'s locks and read mode (#4079). Its own
files (`crates/velt_common/tests/runtime_exports.txt` lists the same 8):

| File | Exports | Leaves with |
|---|---:|---|
| `io.rs` (as velt_rt's output was) | 5 | F1 |
| `panic.rs` (`velt_rt_exit`) | 1 | M3 |
| `entry.rs` (`__main_void` for WASI's `_start`, `velt_start` for the JS glue) | 2 | kept as std code: M5 |
| `host_turn.rs`, `platform.rs` (the JS host's `velt.done`, the host services) | 0 | kept as std code: M5 |

The executor (`task/`), the file system (`fs/`, F2), the TCP stubs (`net.rs`), the catch helpers
of `panic.rs` (I), `cell_owner.rs` (G2), `host.rs` (#4578), the throw slot, the top-level `await`
mark, `handle.rs`, `velt_rt_isatty` (R-W), `shared.rs` (#4079, and its `velt_rt_statics` with
K S4) and the live views (D3) are gone.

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

Done (M2, with track L's JIT on std's heap hooks): no runtime reads the table any more. `velt
dev`'s programs allocate through std's checking allocator in a debug `velt`, so the JIT's
`velt_main` hands the table to `heapEnd` as a linked program's does, and the JIT host's counters,
`velt_rt_statics` and `statics.rs` are gone. What follows is how it stood before.

Under the JIT, `velt_main` called `velt_rt_statics(t)` before anything else when the program has
static atomics holding a reference. `t` is a read-only table with the address of the function that
releases them (velt_vir `static_atomic.rs`). The table exists because the JIT host's exit calls
that function, and the runtime is linked before the program exists, so it cannot name it. Since
the string core's end (K S4) the table no longer holds `STR_EPOCH`'s address, which std bumps
itself, and WebAssembly programs make no call. Since L B1 a linked native program's leak counters
are std's (`heapEnd`), so its `velt_main` makes no call either: with std's checking allocator the
table is `heapEnd`'s argument, and without it there is none (M2's first part).

The release function is the program's: lowering generates it in `velt_main`'s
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
| `stats::freeze`, `report` (strings and output) | the counters in std (K S4, the stdout writer) |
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
   Done in part ahead of M4 (track L): in a debug `velt`, `velt dev`'s programs and the library's
   objects allocate through std's checking allocator (`debug-runtime`, the leak counters and
   checks); `velt` exports the `mi_*` functions next to `velt_rt_*` and the JIT's symbol table
   carries them (veltc `dev/process_statics.rs`). A release `velt`'s JIT keeps the runtime's
   allocator, the same mimalloc: it counts nothing, and std's plain hooks as Cranelift compiles
   them cost about 117 instructions more per allocation loop iteration than the runtime's call
   (+5.5% to +13% on allocation-heavy programs). M4 gives the plain hooks to the library, or a
   faster path, before the release JIT moves.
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
| M2 statics without a table | done: the JIT's `velt_main` hands its table to `heapEnd` (track L, the JIT on std's heap hooks); first part done with K S4's end (the table's `str_epoch` slot, velt_rt_wasm's `velt_rt_statics`) and L B1 (a linked native program makes no `velt_rt_statics` call; its table is `heapEnd`'s) | velt_rt's `velt_rt_statics`, `statics.rs`; `Rt::Statics` becomes the `processStatics` hook call | the exit path under `VELT_RC_STATS`; the leak-counter goldens for correctness |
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
