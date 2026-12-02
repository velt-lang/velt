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
- No `velt_rt_*` symbol is left, and none of the packages `velt_rt`, `velt_rt_host` and
  `velt_rt_shared`.

## What is left

Counted on `main` from the sources: each `#[no_mangle] extern "C"` function, which is how
`crates/velt_rt/build.rs` builds the JIT's symbol table. Test files are left out. "Callers" are the
places outside the defining crate that name the symbol: the crates that emit or declare calls, and
the std files that declare or call it.

### `velt_rt`: 58 exported functions

| Area | Symbols | Callers | Leaves with |
|---|---|---|---|
| Output | `velt_rt_stdout_write_bytes`, `velt_rt_write_str`, `velt_rt_write_bool`, `velt_rt_write_byte`, `velt_rt_flush` | velt_vir (`write_*`); std: `process/stdout.velt`, `process/rt.velt`, and the `velt_rt_write_str` and `velt_rt_flush` calls of about 20 others (`lang/hooks/unwind.velt`, `heap.velt`, `sched_exit.velt`, …) | the stdout writer in std ([#3930](https://github.com/velt-lang/velt/issues/3930), [#3950](https://github.com/velt-lang/velt/issues/3950), [#3951](https://github.com/velt-lang/velt/issues/3951)) |
| Latch and shared promises | `velt_rt_latch_new`, `_free`, `_open`, `_wait`, `velt_rt_fut_id`, `velt_rt_fut_share` | velt_vir, velt_common; std: `lang/hooks/sched*.velt`, `lang/promise/block.velt`, `prelude/async_generator.velt`, `sync/output.velt` | G1 ([#4048](https://github.com/velt-lang/velt/issues/4048)), J ([#4059](https://github.com/velt-lang/velt/issues/4059), [#4060](https://github.com/velt-lang/velt/issues/4060)) |
| Top-level await's mark, cell checks | `velt_rt_tla_at`, `velt_rt_cell_new`, `_use`, `_give`, `_copy`, `_free` | velt_vir (lowering's cell checks), velt_sema; std: `lang/hooks/sched_cells.velt`, `process.velt`, `sched_end.velt` | G2 ([#4067](https://github.com/velt-lang/velt/issues/4067)) |
| Live views | `velt_rt_view_get`, `_put`, `_remove`, `velt_rt_array_view_get`, `_put`, `_remove`, `_cold` | velt_vir | D3 ([#4027](https://github.com/velt-lang/velt/issues/4027)) |
| Panic and throw location | `velt_rt_panic`, `velt_rt_exit`, `velt_rt_set_throw_loc`, `velt_rt_clear_throw_loc`, `velt_rt_throw_loc`, `velt_rt_uncaught_report` | velt_vir, velt_opt, velt_codegen_cl (`velt_rt_exit`); std: `lang/hooks/unwind*.velt`, `sched_node_loc.velt`, `sched_exit.velt`, `test/rt.velt` | I2 ([#4134](https://github.com/velt-lang/velt/issues/4134)), then I1 |
| Strings | `velt_rt_str_concat`, `_append`, `_join`, `_from_bool`, `_clone`, `_own`, `_drop`, `_cmp`, `velt_rt_str_byte_slice` | velt_vir, velt_opt, velt_codegen_llvm (inline fast paths of `concat`, `drop`, `cmp`, `byte_slice`); std: `prelude/array_join.velt`, `prelude/compare.velt`, `lang/string/case*.velt`, and `velt_rt_str_byte_slice` in 22 files | K: S3, S4, S5 ([string-core.md](string-core.md)) |
| The builder | `velt_rt_strbuf_new`, `_adopt`, `_commit`, `_push_str`, `_push_bytes`, `_push_words`, `_push_u8s`, `_push_bool`, `_push_byte`, `_push_inspect_str`, `_push_inspect_key`, `_finish`, `_drop` | velt_vir, velt_opt, velt_sema (`_push_words`); std: 31 files that build text (JSON, case, regex, `StringBuilder`, inspect) | K: S2 with S4 |
| Memory | `velt_rt_alloc`, `velt_rt_realloc`, `velt_rt_free` | velt_vir, velt_opt (`heap_calls` makes release builds call std's `lang/hooks/heap.velt`), velt_codegen_llvm (allocator attributes), velt_sema, veltc (`driver/heap_hooks.rs`) | L |
| Thread yield | `velt_rt_thread_yield` | std: `sync/backoff.velt` (declared in `sync/rt.velt`) | none yet: M1 below |
| Entry and statics | `velt_rt_start`, `velt_rt_statics` | `velt_rt_start`: velt_codegen_cl (`entry.rs`, the entry object of shared-runtime builds). `velt_rt_statics`: velt_vir (`lower/rt.rs`, `static_atomic.rs`: `velt_main`'s first call), veltc, velt_common; std: `lang/hooks/process_statics.velt` | M2, M3 below |

The stdout writer, G1 and J remove 11 of these together. G2, D3, I, K and L remove 44 more. That
leaves `velt_rt_thread_yield`, `velt_rt_start` and `velt_rt_statics`, which are this note's.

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
| Rust futures | `task/leaf.rs`, `task/waker.rs` | velt_rt_wasm's executor (`#[path]`) and the ABI tests |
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

### `velt_rt_wasm`: 144 exported functions of its own

`velt_rt_wasm` also compiles 13 of velt_rt's files in by `#[path]`: the string core, the builder,
memory, views, top-level await, statics, handles, results, byte arrays, inspect, `freed.rs` and
string arrays. Their exports leave with the native tracks above. Its own files:

| File | Exports | Leaves with |
|---|---:|---|
| `task/` (local 15, abort 8, spawn 7, mod 6, order 5, latch 4, identity 3, executor 3, all 3, race 2, shared, boxed, block_on 1 each) | 59 | the executor in Velt on WebAssembly ([#3905](https://github.com/velt-lang/velt/issues/3905)) |
| `shared.rs` (atomics, `Mutex` and `RwLock` words, lock modes; also `velt_rt_thread_yield` and `velt_rt_statics`) | 20 | C on WebAssembly ([#4079](https://github.com/velt-lang/velt/issues/4079)); the last two with M1 and M2 |
| `fs/` | 20 | F2 ([#4095](https://github.com/velt-lang/velt/issues/4095)) |
| `panic.rs` (as velt_rt's, plus `velt_rt_catch_arm`, `_take`, `_settled`, `_message`, `_free`) | 11 | I |
| `net.rs` (TCP stubs that fail with `ENOTSUP` or `EBADF`) | 10 | none yet: std's `net` returns the same errors on wasm targets without a call (M5) |
| `io.rs` (as velt_rt's output, plus `velt_rt_isatty`) | 6 | F1 |
| `cell_owner.rs` | 5 | G2 |
| `host.rs` (`velt_rt_host_release`, `velt_rt_host_clone`; the glue's `velt_host_str_ptr`, `_str_len`, `_alloc`, `_str_new`, `_bytes_new`) | 7 | kept as std code: M5 |
| `host_turn.rs` (`velt_rt_host_main`, `velt_turn`, `velt_settle`), `host_promise.rs` (`velt_rt_host_promise`) | 4 | kept as std code: M5 |
| `entry.rs` (`__main_void` for WASI's `_start`, `velt_start` for the JS glue) | 2 | kept as std code: M5 |

WebAssembly allocates through Rust's global allocator: dlmalloc on `wasm32-unknown-unknown`, and
wasi-libc's `malloc` on `wasm32-wasip1`. Track L moves that.

## Design

### Process statics without a table

`velt_main` calls `velt_rt_statics(t)` before anything else. `t` is a read-only table with the
address of the function that releases the program's static atomics, and the address of std's
`STR_EPOCH` (velt_vir `static_atomic.rs`). The table exists because Rust code reads and writes
those words, and the shared runtime is linked before the program exists, so it cannot name them.

Once the string core (K) and the leak counters are std's, std reads `STR_EPOCH` and calls the
release function directly; they are its own symbols. Then the table, `velt_rt_statics`,
`statics.rs` and `Rt::Statics` in lowering go, and process statics are ordinary std static
atomics (`std/lang/hooks/process_statics.velt`). A prebuilt object that shares one with the
program imports it as any object imports a symbol. The JIT is the exception (below).

### Entry in std

Every native executable gets the generated entry object that shared-runtime builds already get
(velt_codegen_cl `entry.rs`). Its `main(argc, argv)` returns `processMain(velt_main)`, a std hook
of a new file `std/lang/hooks/process_main.velt`. What `init` and `finish` do moves as follows:

| In velt_rt (`entry.rs`) | In std |
|---|---|
| `mem::configure()` (mimalloc options) | `processMain`'s first call: `mi_option_set_default` through `declare c` |
| the Rust panic hook | nothing: no Rust code is left to panic |
| `init_stdout()` | already std's with the stdout writer |
| `ignore_sigpipe()` | `signal(SIGPIPE, SIG_IGN)` through `declare c`, on Unix |
| `debug_alloc::claim_faults()`, `check_quarantine()` | the debug allocator in std (track L) |
| `stats::settle`, `freeze`, `report` (strings and output) | the counters in std (K S4, the stdout writer) |
| `statics_drop_at_exit()` | a direct call of the release function |
| `flush_stdout()` | std's writer's flush |

`argc` and `argv` stay unused: std reads the arguments from the OS
(`std/process/args_read.velt`). `velt_rt_start`, the C `main` in Rust, `run_main` and `entry.rs`
go.

### `velt dev` once `velt_rt_host` is gone

The JIT reaches prebuilt std code through a shared library
([#4279](https://github.com/velt-lang/velt/issues/4279)): the prebuilt objects are linked once
per cache key into a library that `velt dev` loads, and the JIT resolves the `velt_hook_*`
symbols the program calls through `dlsym`. Without `velt_rt_host`, that library is the whole
runtime:

1. **Every prebuilt module goes into the library**, not only the 9 that keep no state of the
   program's. A module's process statics and thread-locals are defined by the library, and the
   JIT program imports their addresses through `dlsym`, as it imports functions. The dynamic
   loader cannot see symbols defined in JIT memory, so the direction is the reverse of an
   executable's, where the program's object defines them. Thread-locals in a library opened at run
   time use the general-dynamic model on all three OSes.
2. **The allocator.** The JIT program, the library and `velt` must use one mimalloc, so a block
   allocated on one side can be freed on the other. veltc depends on the `mimalloc` crate and names
   it as `velt`'s global allocator: compiler code, not runtime. `velt` exports the mimalloc entry
   points std declares (`mi_malloc`, `mi_malloc_aligned`, `mi_realloc`, `mi_realloc_aligned`,
   `mi_free`, `mi_zalloc`, `mi_zalloc_aligned`, `mi_option_set_default`) instead of
   `velt_rt_*`. The JIT's symbol table is that list. The library leaves them undefined, as it
   leaves `velt_rt_*` undefined.
3. **The C library.** The library's and the program's `declare c` calls of libc resolve against
   the libc `velt` already loads.
4. **The start.** The host looks up `processMain` (a `velt_hook_*` symbol of the library), and
   calls it with the JIT's `velt_main`, in place of `velt_rt_host::entry::run_main`.
5. **When the library is missing.** No linker, or a library that doesn't load: the modules are
   compiled into the JIT program, as #4279 does for its modules.
6. **Windows.** `velt.exe` exports nothing, so the library cannot call into it. `velt.exe` exports
   the mimalloc entry points through a module-definition file, and the library links against the
   import library the toolchain build makes. Until then, Windows compiles the modules in.

`velt dev`'s programs do not use the debug allocator (`VELT_RT_DEBUG_ALLOC`); `velt_rt_host`
leaves it out too.

### Debug builds once `velt_rt_shared` is gone

A debug build links the program's object, the entry object, std's prebuilt objects and mimalloc.
`velt_rt_shared` saves a static link of the whole Rust runtime, several seconds. Std's prebuilt
objects are already linked statically into every debug build, and mimalloc is one C library,
so a debug build links everything statically: there is no shared runtime
library, and no `-rpath`, DLL copy or install name. velt_link's `shared.rs` goes.

### mimalloc without velt_rt

`libmimalloc-sys` builds mimalloc from C as part of velt_rt's Cargo build. Without velt_rt, the
toolchain build compiles mimalloc into `libmimalloc.a` (`mimalloc.lib` on Windows) and ships it
in the toolchain's `lib/`, where velt_link finds the runtime library today (`find_runtime_lib`,
`$VELT_RT_LIB`). It is built for each native target with the C compiler the build already uses
for `libmimalloc-sys`. The debug runtime's marker (`VELT_RT_DEBUG_BUILD`) goes with velt_rt, and
so does velt_link's check that a release build links no debug runtime: the cache key of a
prebuilt std object names the profile that links it (veltc `std_cache/key.rs`), so a release
build never gets a debug one.

### What WebAssembly keeps

No Rust crate. The JS host's boundary becomes std code:
- the entry: `__main_void` for WASI's `_start`, and `velt_start` for the glue;
- the turns: `velt_turn`, `velt_settle`, and `velt_rt_host_main`, which a std function replaces;
- host promises;
- the conversions the glue calls: `velt_host_str_ptr`, `velt_host_str_len`, `velt_host_alloc`,
  `velt_host_str_new`, `velt_host_bytes_new`.

They need std functions exported from the module under fixed names, which velt_link does today
for the runtime's symbols. The allocator is a C `malloc` built for the target: wasi-libc's on
`wasm32-wasip1`, and on `wasm32-unknown-unknown` one shipped with the toolchain (open question 4).
The executor and the OS side are std's (#3905, F1, F2), and the TCP stubs become std's `net`
returning `ENOTSUP` without a call.

## Order

Each step deletes its symbols with their rows in `docs/internals/contracts/rt_abi*.md`,
`crates/velt_rt/tests/std_externs.rs` and velt_rt_wasm. Each is measured against its base by
cachegrind instructions within 3 percent, plus the build cost of hello and app10k.

| Step | Needs | Deletes |
|---|---|---|
| M1 the thread yield | nothing | `velt_rt_thread_yield` (both crates): std calls `sched_yield` (POSIX) or `SwitchToThread` (Windows) through `declare c`, and nothing on WebAssembly's one thread |
| M2 statics without a table | K S4 (the epoch bump), the counters in std | `velt_rt_statics` (both crates), `statics.rs`, `Rt::Statics` |
| M3 entry in std | the stdout writer, I, L, M2 | `main`, `velt_rt_start`, `entry.rs`, the panic hook; every executable gets the entry object |
| M4 the JIT on its library | M3, every prebuilt module's statics defined by the library | `velt_rt_host`, `abi_symbols.rs`, `build.rs`'s table; `velt` exports mimalloc |
| M5 the crates | every track, M1 to M4, the wasm executor, F1, F2 | `velt_rt`, `velt_rt_shared`, velt_link `shared.rs` and `runtime_profile.rs`, `velt_rt_wasm` (its boundary to std) |

M1 stands alone and can go first. M4 can be measured once K is done: the start of `velt dev` cold
and warm and one reload, for hello and app10k, on Linux, macOS and Windows, against compiling the
modules in.

## Alternatives considered

**Link std's prebuilt code into `velt` when the toolchain is built.** The JIT would need no
library, but `cargo build` cannot compile Velt code, so the toolchain build needs two stages, and
an edited `VELT_STD` would leave the linked code stale. It still needs the library for that case.

**Keep a shared runtime library for debug builds, made of std's prebuilt objects.** It would save
linking those objects into each debug build, but it brings back the library's install name, rpath
and DLL copy for a link that is already fast: std's prebuilt objects are linked statically today.
Open question 2 asks for the measurement that decides it.

**Keep a small Rust crate for WebAssembly's JS boundary.** The boundary is a few hundred lines of
conversions and turns, which std can express with exported functions. A Rust crate would keep a
second toolchain in the wasm build for those few hundred lines.

## Open questions

1. **`velt`'s exports on Windows.** Exporting mimalloc's entry points from `velt.exe` needs a
   module-definition file and an import library made by the toolchain build. Do we take that on
   for M4, or does Windows `velt dev` compile the modules in until a Windows-specific step?
2. **Debug builds' link.** Static linking (above) assumes std's prebuilt objects plus mimalloc
   link in about the time `velt_rt_shared` saves. Is the deciding row a debug build of hello and
   app10k on three OSes, static against today's shared library, with the static link kept if it
   is within 10 ms?
3. **mimalloc's build.** A step of `cargo xtask` that compiles mimalloc's C sources per target
   (the sources vendored as `libmimalloc-sys` vendors them), or a build script of a non-runtime
   crate that only compiles C? The goal rules out new runtime Rust, not a C build.
4. **The allocator on `wasm32-unknown-unknown`.** wasi-libc's `malloc` (dlmalloc) built for that
   target and shipped with the toolchain, or an allocator written in Velt over `memory.grow`?
   The second needs no C toolchain for wasm, but it is new code to keep fast.
5. **Exported names from std.** WebAssembly's boundary needs std functions exported under fixed
   names (`velt_start`, `velt_turn`, `velt_host_*`). Is that an internal attribute of std's hooks
   (like `@intrinsic`), or the public `@export` that native packages use?
6. **`velt_text`.** It stays a dependency of `velt_syntax` (the compiler). Once the runtime is
   gone, its runtime parts (0.7k lines) have no user: delete them in M5, or move what the
   compiler still uses into `velt_syntax`?
