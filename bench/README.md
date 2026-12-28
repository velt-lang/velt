# Benchmarks

Programs and harnesses that measure Velt's generated code, standard library, runtime and
compiler, most of them against Rust, Node and Bun. [RESULTS.md](RESULTS.md) holds the latest
results of the suites at this level and the lessons from past optimization work;
[FINDINGS.md](FINDINGS.md) lists the open performance gaps.

## Top level

| path | what |
|---|---|
| `*.velt`, `rust/`, `node/` | the micro suite: `bench/run.sh [runs]` (Windows: `pwsh bench/run.ps1 -Runs N`) builds each program with Cranelift (debug and release) and LLVM, the Rust and Node versions, checks they print the same, and prints the table |
| `compare.ps1` | two compilers on the micro suite (or another `-Dir`), interleaved: `pwsh bench/compare.ps1 -Baseline <velt.exe> [-Runs N]` |
| `nightly.sh` | the nightly guard: instructions of each benchmark (cachegrind) against a baseline: `bench/nightly.sh [--baseline FILE] [--out FILE] [--threshold PERCENT] [--velt PATH]` |
| `compare_refs.sh` | `nightly.sh` for two git refs: `bench/compare_refs.sh BASE_REF HEAD_REF WORK_DIR [RUNS]` |
| `run_vs_ref.py` | run speed of two releases: builds each ref's release compiler and runtime, builds the nightly's programs with both, and tabulates instructions, wall time and peak memory, marking rows more than 3% slower: `bench/run_vs_ref.py BASE_REF HEAD_REF WORK_DIR [--runs N]` (Linux, cachegrind) |
| `all_vs_release.py` | every program under `bench/`, an installed release (as users have it, with its own runtime) against a tree: instructions, wall time and peak memory, the rows more than 3% worse first: `bench/all_vs_release.py PREFIX REF HEAD_TREE HEAD_VELT WORK_DIR [--runs N] [--jobs N] [--only SUBSTRING ...]` (Linux, cachegrind; an hour or two) |
| `server_vs_release.py` | an HTTP and a WebSocket server built by the same two sides: instructions and processor time per request, memory idle, after the requests and per open connection (its header; the arguments of `all_vs_release.py`) |
| `compiler_ab.sh`, `runtime_ab.sh` | instructions of every benchmark built by two commits' compilers, or linked against two runtimes |
| `program_instr.sh`, `two_compilers_instr.sh` | instructions of chosen programs built by two refs, or by two `velt` binaries |
| `vir_diff.sh`, `vir_identical.sh` | whether two compilers emit the same VIR for the benchmarks |
| `check_instr.sh`, `module_state_instr.sh`, `counted_field_args.sh` | instruction A/Bs of `velt check` and of specific program shapes |
| `listener_calls.sh` | instructions and wall time of `listeners.velt` and `listeners_writer.velt` (stored functions called with their owner) built by two compilers |
| `rc_stats.ps1` | reference-count operations of each benchmark (`VELT_RC_STATS=1`, debug runtime) |
| `debug_alloc_runs.sh`, `debug_goldens_time.sh` | the cost of the checking allocator (`VELT_DEBUG_ALLOC=1`) |
| `sigx_counts/` | instructions and allocations per request of a page server, and an instruction A/B of three compilers (valgrind): [README](sigx_counts/README.md) |
| `alloc_sites/` | the allocations of a release build by call site (macOS): [README](alloc_sites/README.md) |
| `symbols.sh`, `extended_layouts_mem.sh` | single-question measurements (symbols; memory of extended layouts) |

## Suites

| folder | what | docs |
|---|---|---|
| `benchmarks-game/` | the Computer Language Benchmarks Game against Rust, Go, Node and Bun | [README](benchmarks-game/README.md), [RESULTS](benchmarks-game/RESULTS.md) |
| `typical/` | TypeScript-style workloads, each also run by Node, with Rust ports | [RESULTS](RESULTS.md#typical-typescript-workloads-benchtypical) |
| `async/`, `iter/`, `timers/` | async functions, generators and channels, timer precision | [RESULTS](RESULTS.md#async-benchasync) |
| `json/` | JSON parse and stringify, and the canada / citm / twitter corpora | [RESULTS](RESULTS.md#json-benchjson) |
| `stdport/` | standard-library components against the Rust crate for the same job | [README](stdport/README.md) |
| `math_f32/` | `Math` functions of `f32`s: loops over an `f32[]` against C, two compilers (`loops.sh`), and every `f32` through each against the `number` function rounded (`exhaustive.velt`) | the files' headers |
| `structs/` | the `struct` value type against classes, flat arrays and Rust | [README](structs/README.md) |
| `strings_utf16/` | non-ASCII string workloads against Node | [README](strings_utf16/README.md) |
| `shared/` | `shared<T>` reads, `RwLock` against `Mutex` | [README](shared/README.md) |
| `jsx/` | the TSX fortunes page: hand-written, precompiled and generic | [README](jsx/README.md) |
| `web/` | the six TechEmpower tests with Postgres | [README](web/README.md), [RESULTS](web/RESULTS.md) |
| `http/` | HTTP server scaling, middleware, TLS, and the fetch client | [RESULTS](http/RESULTS.md) |
| `websocket/` | a WebSocket echo and broadcast server against Node, Bun and Rust | [README](websocket/README.md) |
| `chat/` | a chat app (auth, JSON, SQLite, rooms) in Velt, Go, Bun and Node | [README](chat/README.md), [SPEC](chat/SPEC.md) |
| `feed/` | the feed API on SQLite | [README](feed/README.md) |
| `reload/` | `velt dev`: save to first response | [RESULTS](reload/RESULTS.md) |
| `perf_lint/` | the programs behind `velt check --perf`'s rules | [README](perf_lint/README.md) |
| `showcase/` | one run of every comparison on one machine, for the website | [README](showcase/README.md) |
| `compile/`, `spread_order/`, `test_runner/`, `testspeed/` | compile time and memory, `velt test` throughput | [RESULTS](RESULTS.md#compile-time) |
| `simd/`, `simd_bytes/`, `half/`, `crypto/` | SIMD kernels, `f16`, byte search and decoding, HKDF/HMAC | |
| `sigx_page/` | no measurement: do pages made with sigx still build, print what Node prints, and in how many check rounds (`check.sh`) |
| `any_matrix/`, `any_ops/`, `any_text/`, `key_order/`, `map_null/`, `parsed_fields/`, `union_view/`, `virtual_defaults/`, `array_view/`, `typed_array/`, `proxy/`, `ops/`, `inspect/`, `regex/`, `fs/`, `concurrent_map/`, `btree/`, `atomics/`, `fetch/`, `sigx/` | single-feature measurements (instruction counts or timings, some against Rust); each folder's script or program header says what it measures | |

## Performance docs

The result and findings files in `bench/` follow these rules:

1. **A results file holds only the latest measurement of each benchmark.** Each table states the
   machine, the date and the compiler commit it measured ("not recorded" when it is unknown).
   A new measurement replaces the old one; there is no running log of old numbers.
2. **FINDINGS holds only open findings.** A finding that is fixed is deleted; one that is partly
   fixed is rewritten to the gap that remains. Each is checked against the code when it is
   touched.
3. **Past optimization attempts are cut to their lasting lesson**, one or two lines (what was
   tried, why it did or did not pay), or removed.
4. **A dated snapshot file is deleted** once a newer snapshot of the same suite exists, unless
   something links to it as the current result (then that link moves to the newer one).
5. **A plan for work that is done** becomes a README of what exists, or is deleted.

Measure on a quiet machine, or compare by instructions retired (cachegrind on Linux,
`/usr/bin/time -l` on macOS) and interleave A/B runs, best of N; CONTRIBUTING.md has the
details.
