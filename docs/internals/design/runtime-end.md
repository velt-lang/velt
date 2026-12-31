# The end of the Rust runtime

Status: proposed. Issue: [#2196](https://github.com/velt-lang/velt/issues/2196).

## Summary

The other tracks of #2196 each move one area of `crates/velt_rt` into std. What none of them owns
is what is left once those areas have moved:
- the process entry (the C `main`, `velt_rt_start`, the start and end of a run);
- velt_rt itself (the packages that rebuilt its sources are gone: `velt_rt_host`, the runtime
  inside `velt` for `velt dev`, and `velt_rt_shared`, the shared library debug builds linked);
- what WebAssembly kept of `velt_rt_wasm`: nothing, the crate is gone (below).

This note lists what is left in each crate, symbol by symbol with its callers, and the track that
removes each one. It then designs the last part: the entry and statics in std, what an executable
and the `velt dev` JIT link once no `velt_rt` exists, and what WebAssembly keeps.

The end state:
- An executable links the program's object, std's prebuilt objects, mimalloc and the system's C
  library. Its `main` is a small generated object that calls std's start function.
- `velt dev` loads std's prebuilt objects as one shared library, as it loads the prebuilt hook
  modules ([#4279](https://github.com/velt-lang/velt/issues/4279)). That library and the JIT
  program call the mimalloc linked into `velt`.
- No `velt_rt_*` symbol is left, and the workspace has no `velt_rt`
  package.

## What is left

Counted on `main` from the sources: each `#[no_mangle] extern "C"` function. Test files are left out. "Callers" are the
places outside the defining crate that name the symbol: the crates that emit or declare calls, and
the std files that declare or call it.

### `velt_rt`: 29 exported functions

Besides `main` and the debug runtime's marker `VELT_RT_DEBUG_BUILD` (below), on `main` at
`0bc2b4d1` (crates/velt_common/tests/runtime_exports.txt):

| Area | Symbols | Callers | Leaves with |
|---|---|---|---|
| Live views | `velt_rt_view_get`, `_put`, `_remove`, `velt_rt_array_view_get`, `_put`, `_remove`, `_cold` | velt_vir | D3 ([#4027](https://github.com/velt-lang/velt/issues/4027)) |
| Exit | `velt_rt_exit` | gone with M3a: std's `endProcess` (`lang/hooks/exit.velt`) | done |
| Strings | `velt_rt_str_concat`, `_append`, `_clone`, `_own`, `_drop` | velt_vir, velt_opt, velt_codegen_cl and velt_codegen_llvm (inline fast paths of `concat` and `drop`), veltc; std: `_own` in `lang/hooks/panic.velt`, `lang/string/byte_slice.velt`, `case_out.velt` | K: S3, S4 ([string-core.md](string-core.md); #4358, #4392, #4512) |
| The builder | `velt_rt_strbuf_new`, `_adopt`, `_commit`, `_push_str`, `_push_bytes`, `_push_words`, `_push_u8s`, `_push_bool`, `_push_byte`, `_finish`, `_drop` | velt_vir, velt_opt, velt_sema (`_push_words`), veltc; std: about 24 files that build text (JSON, `lang/bytes/*`, inspect, number text) | K: S2 with S4 |
| Memory | `velt_heap_alloc`, `velt_heap_realloc`, `velt_heap_free` | velt_vir, velt_opt (`heap_calls` makes release builds call std's `lang/hooks/heap.velt`), velt_codegen_llvm (allocator attributes), velt_sema, veltc (`driver/heap_hooks.rs`) | L |
| Entry | none (`velt_rt_start` and `main` gone with M3b) | | done |

Gone since this note was first written (57 then): the output, the latch and shared promises,
top-level await's mark, the cell checks, `velt_rt_str_join`, `_from_bool`, `_cmp`,
`velt_rt_str_byte_slice` and the builder's inspect pushes. The views go with D3, the strings and
the builder with K, memory with L. This note's own are gone: `velt_rt_exit` with M3a,
`velt_rt_start` with M3b, `velt_rt_statics` with M2.

Since L's B1 a linked program's report and check are std's
(std/lang/hooks/heap_check.velt, whose `heapExit` takes the place of every `endProcess` call in a
build that links a debug runtime), and so are those of `velt dev`'s programs.

Besides its exports, velt_rt holds what no other track names:

| Piece | Where | What uses it |
|---|---|---|
| The global allocator | `lib.rs`: mimalloc, or `debug_alloc::DebugAlloc` over it in a debug runtime | every Rust allocation of the runtime |
| The debug runtime's marker | `build_profile.rs` `VELT_RT_DEBUG_BUILD` | velt_link `runtime_profile.rs`: warns when a release build links a debug runtime; `velt doctor` |
| Old ABI layouts | `bytes.rs`, `freed.rs`, `str/mod.rs` (the string value's layout) | `mem.rs`'s array bound (`bytes.rs`), the debug allocator (`freed.rs`), velt_rt_wasm's output and `panic.rs` (`bytes.rs`, `str/mod.rs`); they leave with their last users (B2 [#3998](https://github.com/velt-lang/velt/issues/3998), velt_rt_wasm's own files below) |

### `velt_rt_wasm`: gone

`velt_rt_wasm` had no code left: its programs linked it for Rust's compiler_builtins
(`__multi3`). It is deleted (M5); a WebAssembly program links velt_support's archive instead,
which `crates/velt_support/build.rs` makes for each wasm target from the vendored compiler-rt
helpers, compiled by clang, and its JavaScript glue is
`crates/veltc/js/`. `HostRef`'s release
and clone and the exports the JS glue converts host functions' values with are std code
(std/host/rt.velt). The executor, files, sockets, cell checks and catching are std's on
WebAssembly too, and so are a `Mutex`'s and an `RwLock`'s locks and read mode (#4079).

The executor (`task/`), the file system (`fs/`, F2), the TCP stubs (`net.rs`), the catch helpers
of `panic.rs` (I), `cell_owner.rs` (G2), `host.rs` (#4578), the throw slot, the top-level `await`
mark, `handle.rs`, `velt_rt_isatty` (R-W), `shared.rs` (#4079, and its `velt_rt_statics` with
K S4) and the live views (D3) are gone.

Generated code on WebAssembly calls wasi-libc's `malloc` through std's heap hooks (`#heap-c`,
std/lang/hooks/heap_wasm.velt), on both targets: a JS host's module links wasi-libc's `libc.a`,
which the toolchain ships beside its runtime library.

### Names that keep the prefix

Some names start with `velt_rt_` without being runtime symbols: the externs lowering emits
that a std hook replaces on every target (the futures' and tasks' `velt_rt_fut_*`,
`velt_rt_spawn*`, `velt_rt_all*`, …). The hook table keeps no record of the externs its hooks
replaced (M5 step 4e).

M5's renames gave the others names of their own: the std functions written in Velt that kept
the name of the extern they replaced are camelCase (`velt_rt_child_spawn` is `childSpawn`,
`velt_rt_tcp_listen` `tcpListen`), the backends' intrinsics `velt_rt_math_*` are `velt_math_*`,
and the externs only the executor in Velt serves (`velt_rt_timer_*`, `velt_rt_latch_*`,
`velt_rt_keep_alive_*`, `velt_rt_microtask`, `velt_rt_task_id`, `velt_rt_uncaught_now`, through
velt_common's `SCHED_EXTERNS`) are `velt_sched_*`, the allocator's calls `velt_rt_alloc`,
`velt_rt_realloc` and `velt_rt_free` are `velt_heap_alloc`, `velt_heap_realloc` and
`velt_heap_free`, and a module's state `velt_rt_module_state`, `velt_rt_module_block` and
`velt_rt_module_ready` is `velt_module_state`, `velt_module_block` and `velt_module_ready`
(rt_abi.md "Memory", "Module state").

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

Done with M3b, in the shape accepted on #2196 (comment 7458365985) in place of a
`processMain(velt_main)`: `velt_main` itself calls std at its start and end, and the entry object
only calls `velt_main`. Every native executable gets that object, `int main(int argc, char **argv)
{ return velt_main(); }` (velt_codegen_cl `entry.rs`, linked by veltc `link.rs`). It names nothing
of std's, so it is the same for every program of a target. What `init` and `finish` did:

| In velt_rt (`entry.rs`) | In std |
|---|---|
| `mem::configure()` (mimalloc options) | `heapStart`'s `blockStart` (heap_mimalloc.velt), `velt_main`'s call in every native build with the heap hooks |
| the Rust panic hook | none: a Rust panic in the runtime's remaining code is a bug, which aborts with Rust's message |
| `ignore_sigpipe()` | `processStart` (std/lang/hooks/exit.velt, `#process-start`), `velt_main`'s first call on a native target: `signal(SIGPIPE, SIG_IGN)` through `declare c` on macOS and Linux |
| `debug_alloc::claim_faults()`, `check_quarantine()`, `stats::freeze`, `report`, `statics_drop_at_exit()` | `heapStart`, `heapEnd`, `heapExit` of std's checking allocator (L B1) |
| `flush_stdout()` | std's writer's flush at `velt_main`'s returns |

`argc` and `argv` stay unused: std reads the arguments from the OS
(`std/process/args_read.velt`).

`velt dev`'s host calls a JIT program's `velt_main` (and so `processStart`); its end is std's too,
as the JIT allocates through std's heap hooks.

### `velt dev` without the runtime

The JIT reaches prebuilt std code through a shared library
([#4279](https://github.com/velt-lang/velt/issues/4279)): the prebuilt objects are linked once
per cache key into a library that `velt dev` loads, and the JIT resolves the `velt_hook_*`
symbols the program calls through `dlsym`. `velt` holds no runtime, so that library is the whole
runtime:

1. **Every prebuilt module goes into the library**, not only the 9 that keep no state of the
   program's. The dynamic loader cannot see symbols defined in JIT memory, so neither the program
   nor `velt` can leave a process static to the JIT. On `main`, `velt` defines the process statics
   the library shares (in C, veltc `dev/host.c`, `velt_process_*`), the JIT session takes
   them for the program's words, and the library imports them from `velt`; `dev/host.c`
   does the same for the hooks std's objects call out to. That keeps one word per process static
   across reloads, which load a new library, so M4 keeps it: the words of each module it moves
   into the library join veltc's list. A module's thread-locals are defined by the library, in
   one more unit compiled at its link (velt_codegen_llvm `tls_library.rs`) with both accessors of
   each, exported; a JIT program that uses one calls its accessors there, as it calls the hooks.
   The objects keep their `initialexec` accesses, which a linked program needs: on Linux a
   library opened at run time takes them from glibc's spare static TLS, which the few words fit;
   Mach-O and COFF have one model. Done: every prebuilt module is in a library but TLS and
   regular expressions. The rule: a module whose function's address the C library or a live
   value may hold, or whose private state live code on other threads shares, stays where it is for as long as
   the process lives, as moving it between the program and a library would make that reload restart the
   program, or leave its state in the other copy (module state would start over; workers would
   park on one copy while reloaded code wakes the other). A module's manifest lists the
   functions whose address its object's code takes and the words of its own it writes (`held`
   lines), and veltc puts each such module in a second library, which a process takes when it starts and keeps
   to its end (std-object.md "Under `velt dev`"): std's writer of stdout and stderr (its exit
   flush, registered with the C library, and its buffers), the mutex slow path (its thread end
   call, handed to `pthread_key_create`, and its park table and reader list), the blocks of
   module state (their table), and the process's arguments (kept once read). On Linux each library takes about
   0x90 bytes of glibc's static TLS surplus and is never closed; once that runs out, a library
   no longer loads and the modules are compiled in.
2. **The allocator.** The JIT program, the library and `velt` must use one mimalloc, so a block
   allocated on one side can be freed on the other. veltc depends on the `mimalloc` crate and names
   it as `velt`'s global allocator: compiler code, not runtime. `velt` exports the mimalloc entry
   points std declares (`mi_malloc`, `mi_malloc_aligned`, `mi_realloc`, `mi_realloc_aligned`,
   `mi_free`, `mi_zalloc`, `mi_zalloc_aligned`, `mi_option_set_default`) instead of
   `velt_rt_*`. The JIT's symbol table is that list. The library leaves them undefined, as it
   leaves `velt_rt_*` undefined.
   Done: `velt dev`'s programs and the library's objects allocate through std's hooks, the
   checking ones (`debug-runtime`) in a debug `velt`, and `velt` exports the `mi_*` functions and
   no `velt_rt_*` (veltc `dev/process_statics.rs`). Debug code inlines the hooks' own small
   functions into them (velt_opt `heap_calls` `flatten`), so an allocation is one call that calls
   mimalloc.
3. **The C library.** The library's and the program's `declare c` calls of libc resolve against
   the libc `velt` already loads.
4. **The start.** The host looks up `processMain` (a `velt_hook_*` symbol of the library), and
   calls it with the JIT's `velt_main`.
5. **When the library is missing.** No linker, or a library that doesn't load: the modules are
   compiled into the JIT program, as #4279 does for its modules. That is never an error.
6. **Windows.** A DLL resolves its imports in the modules its import libraries name, so
   `velt.exe` exports what the library takes by name: a module-definition file from veltc
   `build.rs` (`src/dev/host_exports.rs`: the process statics' words, mimalloc's functions, the
   calls-out forwards). The link writes an import library of those names under the running
   executable's file name first, then links the DLL with `lld-link /DLL` (or `link.exe`), which
   exports each `velt_hook_*` entry point; the host loads it with `LoadLibraryExW`
   ([#4281](https://github.com/velt-lang/velt/issues/4281), velt_link `hook_library.rs`). The
   words are data, which a DLL reads through its import address table, so the objects declare
   them `dllimport` on Windows; a static link makes that slot itself.

`velt dev`'s programs in a debug `velt` use std's checking allocator (`VELT_DEBUG_ALLOC`,
`VELT_RC_STATS`), as linked programs do.

### Debug builds

A debug build links the program's object, the entry object, std's prebuilt objects and mimalloc,
all statically, as a release build does: there is no shared runtime library, and no `-rpath`, DLL
copy or install name. `velt_rt_shared` saved a static link of the whole Rust runtime (with Rust's
standard library inside), seconds; mimalloc is one C library.

The static link is judged by #2196's rule for build cost: hello, a medium program and app10k;
check, debug and release; instructions with a fresh `VELT_HOME`, within 3 percent, and binary
size. Cachegrind does not follow the linker, so the link step is also timed by wall clock,
interleaved, best of N, on Linux, macOS and Windows.

### mimalloc without velt_rt

The crate `velt_support` has no code: its build script compiles mimalloc's C sources (those of
`libmimalloc-sys`, so `velt` and programs use one pinned version) and the compiler helpers LLVM's
code calls: the 128-bit integer helpers of LLVM's compiler-rt builtins, vendored in
`crates/velt_support/compiler-rt/` (none on MSVC, where no program links one), for
WebAssembly and Linux arm64 also the 128-bit float helpers wasi-libc's and musl's `printf` and
`strtod` call, and for Linux arm64 the outline-atomics helpers (`__aarch64_*`, with the
constructor that reads the CPU's `AT_HWCAP` for LSE). No object of the Rust toolchain's
`compiler_builtins` is in it. veltc
depends on the crate, so a build of `velt` alone gives a checkout a working `velt run`, and
mimalloc is compiled once per Cargo build, never per Velt build. The archive goes where velt_link
finds the runtime library (`find_runtime_lib`, `$VELT_SUPPORT_LIB`): `libvelt_support.a`
(`velt_support.lib` on Windows) beside `velt`, or a toolchain's `lib/`; the packaging scripts
build it for the toolchain's cross targets.

The debug runtime's marker (`VELT_RT_DEBUG_BUILD`) goes with velt_rt. velt_link's check that a
release build links no debug runtime is gone: whether a program has std's debug checks is
whether `velt` is a debug build. The cache key of a prebuilt std object names
the profile that links it (veltc `std_cache/key.rs`), so a release build never gets a debug one.

### What WebAssembly keeps

No Rust crate. The JS host's boundary becomes std code:
- the entry: `__main_void` for WASI's `_start`, and `velt_start` for the glue (the LLVM backend's
  second name of `velt_main`);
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

The allocator is wasi-libc's dlmalloc on both targets. The
executor and the OS side are std's (#3905, F1, F2), and the TCP stubs become std's `net`
returning `ENOTSUP` without a call.

### `velt_text`

Gone: no part of the runtime uses it any more, and the one function the compiler used
(`fmt::push_f64`) is in velt_syntax `js_number.rs`.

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
| M3 entry in std | the stdout writer, I, L (B1: the quarantine check and the guard in std), M2 | done: M3a `velt_rt_exit` (std's `endProcess`); M3b `main`, `velt_rt_start`, `entry.rs`, the panic hook, `mem::configure`; every native executable gets the entry object; the `velt dev` host calls `velt_main` itself (`run_main` deleted) | hello's run instructions (start and exit), executable size, build cost of hello and app10k (debug and release), and the start of `velt dev` |
| M4 the JIT on its library | done: `velt_rt_host` and the JIT's table of runtime symbols (the JIT and source generators allocate through std's heap hooks). Left: M3, every prebuilt module's statics defined by the library | the modules the library holds leave each JIT program | the start of `velt dev` cold and warm and one reload, for hello and app10k, on Linux and macOS, against compiling the modules in; the library's size per key |
| M5 the crates | every track, M1 to M4, the wasm executor, F1, F2 | `velt_rt`, `velt_rt_shared`, velt_link `shared.rs` and `runtime_profile.rs`, `velt_rt_wasm` (its boundary to std); the `velt_rt_` names left in std | the link time of debug builds of hello and app10k on three OSes (wall clock, best of N, interleaved), `velt`'s binary size and the toolchain's size on disk, against the shared runtime |

M1 is done: `Backoff` yields through std's `#thread-yield` (std/sync/yield_*.velt).

M5 goes in four steps: (1) native programs link `velt_support`'s archive (mimalloc and the
compiler helpers) in place of velt_rt's static library (#4748); (2) debug builds link it
statically too, and `velt_rt_shared` is deleted (#4762); (3) `velt_rt` is deleted: velt_rt_wasm
owns the two files it still compiled from it (`bytes.rs`, `mem.rs`) and its
two ABI tests (`documented_abi`, `std_externs`), and `link_check` goes, since every test that
builds a program links the archive the same way; (4) the `velt_rt_` names left in std and the
compiler.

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
