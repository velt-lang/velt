# sigx server rendering on 1..N cores (#5224 P0)

How fast can Velt serve a sigx server-rendered page on every core, measured before shared-nothing
workers (#5224) are built? This compares, on the same pages and the same machine:

| runtime | what runs |
|---|---|
| `velt` | N Velt processes on one port (`SO_REUSEPORT`), each rendering on its main task: no worker threads, no module lock. The upper bound for shared-nothing workers. |
| `velt-serve` | **Velt today**: one process, the render behind `velt/net/http/server`'s `serve` on N workers (`VELT_THREADS=N`). |
| `velt-sigx` | N Velt processes as `velt`, rendering with **sigx 1.0.2 itself** from npm (on a compiler with open fixes, below). |
| `node` | Node 22 `cluster` with N workers, sigx 1.0.2's `renderToString` on `node:http`. |
| `bun` | N Bun processes, `Bun.serve({ reusePort: true })`, the same bundle as Node. |

**The pins are sigx 1.1.4 now; every number below was measured with 1.0.2.** 1.1.4 fixes a security
hole of the versions before it (GHSA-92x3-2fj3-52fm): an object from user data that looks like an
element is no longer rendered as one, so code that makes elements by hand must use `jsx()` (the
pages here use JSX). Unpatched, it builds on Velt's main (33a22e1a1) with `BUILD_SIGX=1`, and its
HTML, the provider's and Node's are byte-identical for both pages.

## sigx 1.0.2 itself on Velt (`velt-sigx`)

sigx 1.0.2 from npm, unpatched, builds on `claude/sigx-stack` b47e3dcf2 (main 3c03cab6e with the
open sigx fixes) merged with #5234 (the #5212 fix) and #5167 (which clears the #5231 ICE there);
the merge has one conflict, in `readonly_array_cast.rs`, resolved to sigx-stack's side. On main
merged with only #5234 and #5167, `velt check` still reports two errors in sigx's sources (below).
Built with `BUILD_SIGX=1 ./build.sh`, its HTML is byte-identical to Node's for both pages.

**Compiled by Velt, sigx's own renderer is slower than on Node: 0.28× Node's throughput on
`/table` and 0.33–0.40× on `/small`, at every process count.** N processes still scale (the
target's shape holds), and a process uses 30–34 MB against Node's 110–140 MB. Same machine and
method as below; the Node rows were measured just before the Velt rows, on the same idle machine:

#### `/small`

| procs | runtime | req/s | vs Node | p50 ms | p99 ms | CPU µs/req | RSS total MB | RSS/process MB |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | velt-sigx | 6,336 | 0.39× | 9.48 | 17.03 | 157 | 32.1 | 32.1 |
| 1 | node | 16,051 | 1.00× | 3.57 | 15.26 | 62 | 177.0 | 177.0 |
| 2 | velt-sigx | 11,266 | 0.33× | 5.05 | 10.19 | 176 | 61.1 | 30.6 |
| 2 | node | 34,515 | 1.00× | 1.71 | 9.13 | 58 | 361.2 | 120.4 |
| 3 | velt-sigx | 18,727 | 0.34× | 3.23 | 7.08 | 160 | 88.7 | 29.6 |
| 3 | node | 55,412 | 1.00× | 0.99 | 4.33 | 54 | 474.9 | 118.7 |
| 4* | velt-sigx | 22,209 | 0.40× | 2.60 | 8.12 | 159 | 117.8 | 29.4 |
| 4* | node | 55,178 | 1.00× | 1.01 | 5.79 | 54 | 702.0 | 140.4 |

#### `/table`

| procs | runtime | req/s | vs Node | p50 ms | p99 ms | CPU µs/req | RSS total MB | RSS/process MB |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | velt-sigx | 51 | 0.28× | 1050.00 | 1910.00 | 19589 | 33.8 | 33.8 |
| 1 | node | 180 | 1.00× | 207.72 | 945.18 | 5562 | 142.0 | 142.0 |
| 2 | velt-sigx | 108 | 0.27× | 573.55 | 1070.00 | 18483 | 66.4 | 33.2 |
| 2 | node | 403 | 1.00× | 148.08 | 1170.00 | 4958 | 334.2 | 111.4 |
| 3 | velt-sigx | 155 | 0.28× | 392.77 | 654.24 | 19306 | 98.3 | 32.8 |
| 3 | node | 560 | 1.00× | 108.74 | 782.09 | 5332 | 491.4 | 122.9 |
| 4* | velt-sigx | 207 | 0.29× | 297.24 | 492.18 | 19110 | 134.5 | 33.6 |
| 4* | node | 726 | 1.00× | 84.53 | 357.11 | 5347 | 619.8 | 124.0 |

Profile of one `velt-sigx` process at one core (`/table`, 43 req/s while profiled; the program is
97% of the samples, the kernel 1%; full lists in `results/2026-12-18-profile-sigx-*.txt`):

| cost | share | where |
|---|---:|---|
| `Record<string, any>` / `Map<string, any>` work: `recordExtend` (spreads), `Map.lookup`, `strHash`, key lists (`mapKeyNames`), appends, deletes, constructors and drops | about 27% | every `jsx()` call builds the props as a dynamic record; `splitComponentProps`, `createComponentState` and `serializeOpenTagProps` read them back by key |
| allocation and free | about 22% | mostly under `renderNode` → the component's render → `jsx()` (the props records and their key arrays) |
| sigx's renderer code (`syncSubtreeWorker`, `renderNode`, `jsx`, `normalizeChildren`, `serializeOpenTagProps`, `createComponentState`) | about 10% | |
| `any` calls (`_Ganyapply`), dynamic string drops and shares | a few % | calls through `any`-typed function values |
| RegExp (`execAt`) | 1.7% | sigx's `escapeHtml` tests each attribute value and text with a regex |
| string building | about 4% | |

What shared-nothing changes here: the scaling (as for the provider), and the clone of captured
data (4% on `/small`). What it doesn't: the dynamic records and the allocation behind them,
which are the gap to Node; #379's shaped records are the work that targets them.

## The provider stand-in (`velt`, `velt-serve`)

The pages use sigx 1.0.2 from npm with no patches. sigx 1.0.2 does not build on Velt's
main yet, so the `velt` and `velt-serve` rows render the same pages with the sigx provider written in Velt
(`examples/apps/sigx-ssr/sigx-velt/velt`, the server half of `@sigx/velt`), whose output is
sigx's server-rendered HTML. The HTML is byte-identical to Node's for both pages (checked with
`curl … | md5sum` against the Node server; also Bun = Node).

What blocks sigx 1.0.2 itself (Linux x86_64, release compilers):
- main 4133b0e49: `velt check` doesn't finish (#5212).
- main with a visited set in `ffi_ptr::ptr_in_view_at` / `ptr_or_element_at` (the fix #5212
  describes, local only): two errors in sigx's sources (`in` with a runtime key on `Element` in
  runtime-dom `patchProp.ts:313`; the `useData` overload in `use-data.ts:95`).
- `claude/sigx-stack` b47e3dcf2 (main with the open sigx fixes) with the same visited set:
  `velt check velt/_server.velt` passes in 85 s, and `velt build` stops with `ICE: type Error
  cannot be lowered` at runtime-core `renderer.ts:1046` (#5231, with a ten-line repro).
- Behind `serve` (`velt/_serve.velt`), the same stack reports 15 errors, all `the value of
  property 'value' is a function not written in the literal` in reactivity, runtime-core,
  runtime-dom and server-renderer.

**Do not quote the Velt/Node ratios below as Velt against Node: they compare two different
renderers.** The Velt rows run the hand-written provider, Node and Bun run sigx 1.0.2's real
renderer, and on the large table the provider executes about 7.3× fewer instructions than sigx's
renderer compiled by Velt (measured separately for #379). What is valid as measured: the scaling
shape (`serve` flat, N processes near-linear), the `serve` against N-process comparison, CPU per
request and memory of the Velt server, and the profile's runtime costs, since both Velt rows run
the same renderer.

## The pages

`src/pages.tsx`, written once for every runtime (sigx 1.x component API, JSX through
`@sigx/runtime-core`'s automatic runtime):
- `/table`: js-framework-benchmark's table, 1,000 rows, each a `TableRow` component with four
  cells (237 KB of HTML).
- `/small`: a header, five links, a `Card` component with a signal, a ten-item list (1.6 KB).

`src/render.tsx` builds the data once per process and renders a fresh tree per request with
`renderToString`. The components import `@sigx/runtime-core` rather than the root `sigx`
package: `sigx` also imports `@sigx/runtime-dom/platform` (the DOM renderer), which a server
doesn't need. Node's output is the same either way.

## Results with the provider (`velt`, `velt-serve`)

Linux x86_64 cloud VM, 4 vCPUs (Intel Xeon @ 2.30 GHz), 15 GB, otherwise idle; Node 22.23.5,
Bun 1.4.4, wrk 4.1.0; Velt main 4133b0e49 (release compiler and runtime), 2026-12-18.

Method: servers on cores 0..N-1, wrk on the remaining cores (`taskset`), 64 connections,
HTTP/1.1 keep-alive; per point a 5 s warm-up, then 3 runs of 10 s; the medians are shown.
CPU µs/req = user+sys of all server processes over a run, divided by the requests completed.
RSS is read at the end of each run; for Node it includes the cluster's primary. Rows marked `*`
use all 4 cores for the servers, so wrk shares them (no core left over): those rows understate
every runtime, and p99 there is mostly wrk's own scheduling. At 3 processes wrk has one core,
which limits the `velt` `/small` row (one of its three runs dropped to 71k). Node's `/table` at
1–3 workers had wrk timeouts (2 s), so its p99 there is cut off. Raw lines:
`results/2026-12-18-linux-4core.txt`.

#### `/small`

| procs | runtime | req/s | vs Node | p50 ms | p99 ms | CPU µs/req | RSS total MB | RSS/process MB |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | velt | 41,451 | 2.64× | 1.48 | 2.31 | 24 | 5.4 | 5.4 |
| 1 | velt-serve | 26,123 | 1.66× | 2.29 | 3.91 | 38 | 8.2 | 8.2 |
| 1 | node | 15,694 | 1.00× | 3.66 | 15.23 | 63 | 182.6 | 182.6 |
| 1 | bun | 16,006 | 1.02× | 3.81 | 7.88 | 62 | 36.5 | 36.5 |
| 2 | velt | 80,220 | 3.16× | 0.78 | 1.76 | 25 | 9.0 | 4.5 |
| 2 | velt-serve | 19,966 | 0.79× | 3.01 | 7.13 | 53 | 10.2 | 10.2 |
| 2 | node | 25,350 | 1.00× | 2.25 | 11.86 | 78 | 302.5 | 100.8 |
| 2 | bun | 37,052 | 1.46× | 1.60 | 4.02 | 54 | 75.1 | 37.6 |
| 3 | velt | 138,865 | 3.11× | 0.35 | 0.96 | 19 | 12.4 | 4.1 |
| 3 | velt-serve | 18,512 | 0.42× | 3.17 | 10.37 | 58 | 10.6 | 10.6 |
| 3 | node | 44,588 | 1.00× | 1.31 | 6.40 | 66 | 517.4 | 129.4 |
| 3 | bun | 54,563 | 1.22× | 1.05 | 3.22 | 54 | 114.1 | 38.0 |
| 4* | velt | 134,277 | 2.72× | 0.26 | 6.85 | 19 | 15.5 | 3.9 |
| 4* | velt-serve | 20,332 | 0.41× | 2.90 | 14.81 | 53 | 11.0 | 11.0 |
| 4* | node | 49,402 | 1.00× | 1.11 | 6.04 | 60 | 663.5 | 132.7 |
| 4* | bun | 71,096 | 1.44× | 0.81 | 3.42 | 45 | 155.2 | 38.8 |

#### `/table`

| procs | runtime | req/s | vs Node | p50 ms | p99 ms | CPU µs/req | RSS total MB | RSS/process MB |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | velt | 1,812 | 10.36× | 33.60 | 44.44 | 550 | 7.2 | 7.2 |
| 1 | velt-serve | 1,754 | 10.03× | 35.54 | 53.26 | 567 | 35.7 | 35.7 |
| 1 | node | 175 | 1.00× | 233.17 | 930.65 | 5708 | 127.9 | 127.9 |
| 1 | bun | 160 | 0.92× | 346.70 | 657.03 | 6220 | 47.3 | 47.3 |
| 2 | velt | 3,968 | 11.44× | 16.29 | 23.08 | 501 | 12.0 | 6.0 |
| 2 | velt-serve | 1,683 | 4.85× | 36.53 | 108.58 | 602 | 30.7 | 30.7 |
| 2 | node | 347 | 1.00× | 168.15 | 1140.00 | 5760 | 331.5 | 110.5 |
| 2 | bun | 382 | 1.10× | 162.54 | 295.20 | 5216 | 91.6 | 45.8 |
| 3 | velt | 6,394 | 12.03× | 9.69 | 15.72 | 468 | 17.3 | 5.8 |
| 3 | velt-serve | 1,598 | 3.01× | 35.10 | 232.53 | 639 | 31.4 | 31.4 |
| 3 | node | 532 | 1.00× | 113.68 | 1030.00 | 5621 | 459.9 | 115.0 |
| 3 | bun | 591 | 1.11× | 113.35 | 166.12 | 5065 | 137.0 | 45.7 |
| 4* | velt | 6,555 | 11.16× | 9.37 | 18.64 | 528 | 22.5 | 5.6 |
| 4* | velt-serve | 1,656 | 2.82× | 20.76 | 433.01 | 618 | 40.9 | 40.9 |
| 4* | node | 587 | 1.00× | 105.74 | 478.46 | 6522 | 627.5 | 125.5 |
| 4* | bun | 619 | 1.05× | 95.66 | 192.48 | 6338 | 189.5 | 47.4 |

What the numbers say:
- **N processes scale; `serve` today does not.** From 1 to 3 cores, `velt` goes 1.0 → 2.2 →
  3.5× on `/table` and 1.0 → 1.9 → 3.4× on `/small`. `velt-serve` stays at one core's worth:
  `/table` 1,754 → 1,598 req/s, and its CPU (639 µs/req × 1,598 req/s ≈ 1.0 core at 3 workers)
  shows that only one render runs at a time. `/small` gets slower with more workers (26k →
  18.5k). The server spreads connections (`spreadsConnections()` is true; `velt/_serve.velt`
  prints it) and the 3-worker profile shows `sched_module::lockSlow`, so this is the module
  lock serializing the renders, as #5224's design note expects.
- **The target for shared-nothing workers**: the `velt` rows. Against `velt-serve` at 3 cores
  that is 4.0× on `/table` and 7.5× on `/small`.
- **Against Node**, per core: 2.6–3.2× on `/small`, 10–12× on `/table`, **with a different,
  lighter renderer on the Velt side: not a Velt-against-Node ratio** (see above). Node's
  cluster scales 2.8–3.0× from 1 to 3 workers, a little less than N Velt processes.
  Bun is within 0.9–1.5× of Node.
- **CPU per request** stays flat with the process count for `velt` (19–25 µs `/small`, 470–550
  µs `/table`), and `serve`'s own overhead at one worker is 14 µs per `/small` request
  (38 against 24 µs: the HTTP parser, `Request`/`Response` objects, the handler call).
- **Memory**: a Velt process is 4–7 MB; Node's workers 100–130 MB, Bun's 37–47 MB.

## Profile: one `velt` process at one core

`profile.sh` (perf, `cpu-clock` at 4,999 Hz, 10 s under wrk, this VM has no hardware
counters), symbols kept by linking through a wrapper that drops `-s` (below). Self time, as a
share of all the process's samples, kernel included. Full lists: `results/2026-12-18-profile-*.txt`.

`/table` (1,901 req/s while profiled; kernel 13%, libc 5%, the program 81%):

| # | cost | share | symbols | shared-nothing |
|---:|---|---:|---|---|
| 1 | string building: appends, the builder's growth (memmove), copies into the response | 21% | `text_parts::appendInline`, `str_core::strAppend` / `strPushText`, `__memmove_avx512_unaligned_erms`, `bytes/text::copyText`, `pushI64`, `jsx-runtime::chunk` | remains |
| 2 | the renderer's walk (the provider's `Renderer.render` state machine) | 9.2% | `sigx/node::Renderer.render$poll` | remains |
| 3 | allocation and free | 7.8% (10.9% with mimalloc's slow paths) | `_mi_theap_malloc_zero`, `mi_free`, `mi_malloc`, `_mi_malloc_generic` | remains (P4/P1 remove only the remote frees, none here) |
| 4 | the executor's async nodes: a poll and a drop per awaited element | 7.8% | `sched_node::nodePoll`, `nodeDrop` | remains |
| 5 | HTML escaping | 6.6% | `jsx-runtime::jsxEscape`, `text/html::escapeHtml` | remains |
| 6 | string counts (atomic: `strClone` is a `lock`ed add) | 6.1% | `str_core::strClone`, `strDrop` | **P7** makes them plain adds for strings born in a worker |
| 7 | component setup and the page's render closures | 12% | `component` closures, `TableRow` / `LargeTable` closures | remains (page code) |
| 8 | kernel: sending 237 KB per response over loopback | 13% | `_copy_from_iter`, `tcp_sendmsg_locked`, … | remains |
| 9 | attributes | 2.8% | `jsx-runtime::jsxAttr` | remains |
| 10 | a copy of the handler's captured data on every call | 1.0% | `_Gclone {id; label}[]` | **removed** by the install clone (the design's "per-call copies of the handler's captures") |

`/small` (38,853 req/s while profiled) is dominated by the kernel (53%, loopback networking and
the VM's interrupt accounting: `_raw_spin_unlock_irqrestore` 30%). In the program's half:
string counts 9.0% (`strClone` 6.1%, `strDrop` 2.9%), **the captured 1,000-row array cloned on
every call of the render closure, 5.4%** (cloned for `/small` too, which doesn't use it; the
dwarf call graph shows `answer → createRenderer::{closure} → _Gclone`), string building 8.4%,
allocation 6.0%, escaping 3.8%.

The module lock does not appear in the one-process profile, and no other atomic either apart
from the string counts. In the `velt-serve` profile at 3 workers the lock costs little CPU
(`sched_module::lockSlow` 0.07%): its cost is that the other workers sleep.

So shared-nothing removes, per request: the serialization (the whole multi-core gap above), the
per-call clone of captures (1–5%), and with P7 the atomic string counts (6–9%). It leaves the
renderer's own work: string building, allocation, escaping and the async node per element are
the next targets for the single-core speed.

## Running it

```sh
cd bench/http/workers/sigx
npm ci                                    # sigx 1.1.4, esbuild 0.25.10
./build.sh ../../../../target/release/velt ../../../../std /tmp/sigx-out
VELT_BIN=/tmp/sigx-out/velt-provider VELT_SERVE_BIN=/tmp/sigx-out/velt-provider-serve \
  VELT_SIGX_BIN=/tmp/sigx-out/velt-sigx \
  ./sweep.sh /tmp/sigx-out/sweep.txt "1 2 3 4" 3
python3 -I summarize.py /tmp/sigx-out/sweep.txt
./run.sh velt 2 /table                    # one point
```

`BUILD_SIGX=1 ./build.sh …` also builds the server on sigx itself (`velt/_server.velt`); its log
is `<out>/velt-sigx.log`. Run it
with `VELT_SIGX_BIN=<out>/velt-sigx run.sh velt-sigx …`.

- **`SO_REUSEPORT`**: `velt/net`'s `listen` has no option for it yet (#5224 P4), so `build.sh`
  builds the `velt` server against a copy of std whose `listen` also sets it: one added line in
  `net/fd_socket.velt`, nothing else. `velt-serve` is built against std as it is.
- **Profiling**: `velt build --release` links with `-s`. To keep symbols, link through a wrapper
  that drops it: `VELT_LINKER=<script that runs cc "$@" without -s> velt build --release …`,
  then `PERF=<perf> ./profile.sh <binary> /table <out dir>`.
- `velt/_server.velt` is a measurement harness, not an HTTP server: GET only, no pipelining, no
  bodies, no header limits. Each connection runs in a task pinned to the process's first thread
  (`spawn(…, { on: firstThread })`), where `main` runs.
- The Velt entries' names start with `_` so that `crates/veltc/tests/bench_programs.rs`, which
  compiles every program under `bench/`, skips them: they need `npm ci`'s packages (and sigx
  1.0.2 doesn't compile yet).
