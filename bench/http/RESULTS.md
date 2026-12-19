# HTTP server benchmarks

Velt's HTTP servers (the `http-server` package on `velt/net`) against axum 0.8 and xitca-web
0.8.3. The scripts:

| script | measures |
|---|---|
| `techempower/scaling.sh` | `/plaintext`, `/json`, `/fortunes` of `techempower/server.velt`, axum and xitca-web by worker count |
| `modlock/run.sh` | a handler reading module state against the same handler with captured state |
| `middleware/run.sh` | 0, 1 or 3 middleware of the `next` shape, plus a soak (RSS over 100k requests) |
| `serve_cost/run.sh` | instructions per request of one `serve` handler shape, base against head |
| `tls/run.sh` | HTTPS `/plaintext`, instructions per request and req/s |
| `count.sh` | instructions per request of the techempower and web servers, for comparing two builds |
| `compare.ps1` | A/B of two compilers on `examples/http_hello.velt` with oha, plus an optional soak |
| `fetch/` | the HTTP client ([fetch/README.md](fetch/README.md)) |
| `techempower/run.sh` | the database-free TechEmpower routes ([techempower/RESULTS.md](techempower/RESULTS.md)) |
| `workers/sigx/` | a sigx server render on 1..N cores: N Velt processes, `serve` with workers, Node `cluster`, Bun ([workers/sigx/README.md](workers/sigx/README.md)) |

Shared helpers are in `lib.sh`. The first section is current main; the sections dated 2026-11-11
were measured before native programs ran on the executor in Velt: their "Velt" rows ran on the
runtime's tokio-based executor, and the "Velt std" rows on the executor in Velt, which then had
one worker. `modlock/run.sh` still builds a `velt-std` server with `VELT_SCHEDULER=std`, which
nothing reads any more (`scaling.sh` builds it only when `SERVERS` names it).

## Main against 0.6.0, axum and xitca-web

2026-12-18, main `4133b0e495`, against v0.6.0 (`3282544e59`, the runtime's tokio-based
executor) built and run with the same scripts. Same machine as below; `velt build --release`
with the release runtime, C hooks compiled by clang 23.1.3; axum and xitca-web built by rustc
1.99.0.

Instructions per request (cachegrind counts the server process's user-space instructions only: no kernel time, nothing of the client): `IR_WORKERS="1 4 8" WALL=0 techempower/scaling.sh`, run twice; the
table has the mean of the two runs (they agree within 3% except xitca at 4 and 8 workers, within
6%). 0.6.0's rows: the same script with `SERVERS=velt`, `VELT` its compiler and `SERVER_SRC` its
own `server.velt`. Under cachegrind a process's threads run one at a time, so the rows at 4 and 8
workers count the work of handing connections between workers, not the time workers spend
waiting for each other on real cores.

| workers | route | Velt 0.6.0 | Velt main | axum 0.8 | xitca-web | main vs 0.6.0 | main vs axum | main vs xitca |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | /plaintext | 13,798 | 10,764 | 13,164 | 9,478 | −22.0% | −18.2% | +13.6% |
| 1 | /json | 14,379 | 11,493 | 13,608 | 9,876 | −20.1% | −15.5% | +16.4% |
| 1 | /fortunes | 42,338 | 43,520 | 42,108 | 37,969 | +2.8% | +3.4% | +14.6% |
| 4 | /plaintext | 13,716 | 11,962 | 13,629 | 9,860 | −12.8% | −12.2% | +21.3% |
| 4 | /json | 14,332 | 13,198 | 14,029 | 10,048 | −7.9% | −5.9% | +31.3% |
| 4 | /fortunes | 42,423 | 44,043 | 42,509 | 38,266 | +3.8% | +3.6% | +15.1% |
| 8 | /plaintext | 13,574 | 12,229 | 14,252 | 10,138 | −9.9% | −14.2% | +20.6% |
| 8 | /json | 14,482 | 12,487 | 14,678 | 10,314 | −13.8% | −14.9% | +21.1% |
| 8 | /fortunes | 42,320 | 43,986 | 43,036 | 38,316 | +3.9% | +2.2% | +14.8% |

Against the 2026-11-11 rows below (one worker: 15,248 / 15,912 / 37,885), `/plaintext` and
`/json` need 29% and 28% fewer instructions, and `/fortunes` 15% more.

- **`/plaintext` and `/json`:** below axum and 0.6.0 at every worker count; 14–31% above
  xitca-web. One worker costs 1.3k (`/plaintext`) and 1.6k (`/json`) more than xitca-web; from 1
  to 4 workers Velt adds 1.2–1.7k per request (handing connections to other workers), xitca-web
  0.2–0.4k.
- **`/fortunes`:** above all three. `string[].join` (std/lang/string/join.velt) knows each
  piece's UTF-16 unit count, but commits its result through `commitBuilder`, which counts the
  units of the whole result again, a byte at a time (`countUnits`), when any piece is not ASCII:
  the page's 1.6 KB, for one Japanese fortune and one em dash. That is 10.4k instructions per
  request, about a quarter of the route ([#5208](https://github.com/velt-lang/velt/issues/5208)).

Where the instructions go (`techempower/profile.sh`: cachegrind on a `-g` build, one worker,
20,000 requests on 8 connections, per request):

| `/plaintext` | per request | `/fortunes`, over `/plaintext` | per request |
|---|---:|---|---:|
| HTTP/1 head parser (`http1/head_parser.velt`) | 1,476 | `join`'s unit count (`countUnits` in `commitBuilder`) | 10,429 |
| mimalloc (`mi_free`, `mi_malloc`, …) | 1,033 | mimalloc | 4,540 |
| drops (`Received`, `Head`, `Request`, …) | 910 | the row template (`fortunesPage`'s closure) | 2,856 |
| `checkField` (header validation) | 555 | `escapeHtml` | 2,207 |
| byte writes (`bytes.velt`) | 498 | `strCompare` (the sort) | 1,853 |
| `serveOne`, `respond`, `answer` (`standard.velt`) | 452 | `join`'s copy (`join.velt`) | 1,411 |
| `Out` (`http1/out.velt`) | 438 | drops (`Fortune[]`, `string[]`, …) | 1,144 |

Wall clock, 2026-12-18 (same builds; `techempower/scaling.sh` with `WALL=1`, pinned as in
"Machine and method", taken in a quiet window: load 1.6–2.8 at the 1-worker rounds, 8–10 at the
8-worker rounds, most of it the run itself). Best req/s of 3; user and sys are the server's CPU
time per request (`lib.sh measure_cpu`):

| workers | server | route | req/s | p99 | user µs/req | sys µs/req |
|---:|---|---|---:|---:|---:|---:|
| 1 | Velt | `/plaintext` | 105,439 | 4.27 ms | 3.22 | 4.38 |
| 1 | Velt | `/json` | 104,043 | 4.17 ms | 3.46 | 4.34 |
| 1 | Velt | `/fortunes` | 67,395 | 5.77 ms | 7.39 | 5.28 |
| 1 | axum | `/plaintext` | 111,308 | 3.53 ms | 2.69 | 4.38 |
| 1 | axum | `/json` | 108,978 | 3.70 ms | 2.81 | 4.46 |
| 1 | axum | `/fortunes` | 75,990 | 4.66 ms | 5.90 | 5.19 |
| 1 | xitca-web | `/plaintext` | 124,923 | 3.14 ms | 2.26 | 3.99 |
| 1 | xitca-web | `/json` | 122,373 | 3.06 ms | 2.25 | 4.12 |
| 1 | xitca-web | `/fortunes` | 89,651 | 3.92 ms | 4.89 | 4.53 |
| 4 | Velt | `/plaintext` | 178,603 | 2.36 ms | 8.70 | 9.61 |
| 4 | Velt | `/json` | 172,835 | 2.32 ms | 9.07 | 9.88 |
| 4 | Velt | `/fortunes` | 119,101 | 2.92 ms | 16.70 | 11.79 |
| 4 | axum | `/plaintext` | 180,524 | 2.80 ms | 7.56 | 9.88 |
| 4 | axum | `/json` | 181,316 | 2.64 ms | 7.59 | 9.82 |
| 4 | axum | `/fortunes` | 132,031 | 3.48 ms | 14.34 | 10.93 |
| 4 | xitca-web | `/plaintext` | 221,487 | 2.10 ms | 5.72 | 8.72 |
| 4 | xitca-web | `/json` | 218,482 | 2.17 ms | 5.81 | 8.84 |
| 4 | xitca-web | `/fortunes` | 144,206 | 2.75 ms | 13.44 | 9.91 |
| 8 | Velt | `/plaintext` | 171,147 | 6.23 ms | 8.62 | 10.20 |
| 8 | Velt | `/json` | 166,142 | 6.44 ms | 9.02 | 10.47 |
| 8 | Velt | `/fortunes` | 119,011 | 6.88 ms | 17.07 | 11.42 |
| 8 | axum | `/plaintext` | 178,362 | 3.82 ms | 7.67 | 10.14 |
| 8 | axum | `/json` | 177,887 | 3.90 ms | 7.81 | 10.01 |
| 8 | axum | `/fortunes` | 128,026 | 5.23 ms | 14.77 | 11.27 |
| 8 | xitca-web | `/plaintext` | 223,562 | 5.72 ms | 5.42 | 8.69 |
| 8 | xitca-web | `/json` | 216,685 | 6.10 ms | 5.78 | 8.83 |
| 8 | xitca-web | `/fortunes` | 140,037 | 4.91 ms | 13.53 | 10.39 |

Velt's user time per request on `/plaintext` is 1.2x axum's and 1.4x xitca-web's at 1 worker,
1.15x and 1.5x at 4 workers; at 4 and 8 workers Velt is 1–4% below axum's req/s and
19–23% below xitca-web's, and its 8-worker p99 is the highest of the three. The #4521 stop rule (4 workers at 3.2–3.6 µs/req user, and
ahead of axum and xitca-web at every worker count) is not met.

`techempower/run.sh` right after (unpinned, all 12 CPUs shared by server and oha, one worker
per CPU, `oha -z 5s -c 256`, best of 2; Node 22.24.0):

| server | `/plaintext` | `/json` | `/fortunes` |
|---|---:|---:|---:|
| Velt | 223,731 | 216,986 | 172,308 |
| axum | 224,418 | 235,445 | 185,601 |
| Node (one process) | 30,656 | 30,324 | 23,377 |
| Node (`cluster`, one per CPU) | 116,780 | 112,366 | 80,296 |

Here oha competes with the servers for the CPUs, so these numbers say more about the client
than the server above about 200k req/s.

## Machine and method

Intel i9-8950HK (6 cores / 12 threads, a laptop part; `powersave` governor, turbo on), 30 GB,
Linux 7.2.8, oha 1.16.0, rustc 1.99.1. Client and server on the same machine, pinned with
`taskset` to disjoint CPUs: server on CPUs 0,1,6,7 (physical cores 0 and 1 with their
hyperthreads), oha on CPUs 2–5 (`SERVER_CPUS=0,1,6,7 CLIENT_CPUS=2,3,4,5`). Each round measures
every server once (1 s warm-up, then `oha -z 5s -c 256`, HTTP/1.1 keep-alive); rounds are
interleaved, and the best req/s of 3 is reported. Other builds ran on the remaining CPUs, so
req/s differences under about 30% are noise; instruction counts are not affected. Workers:
`VELT_THREADS`, `TOKIO_WORKER_THREADS` (axum), xitca's `worker_threads`; with 4 CPUs for the
server, 8 workers is oversubscribed.

Instructions per request: cachegrind (`--cache-sim=no`) on the server with one worker (each of
`IR_WORKERS` since 2026-12-18), run twice, serving 2,000 and 12,000 requests on 8 connections:
(Ir(12k) − Ir(2k)) / 10k, so startup and shutdown cancel out.

## Velt by worker count

2026-11-11, commit ac6d91007. Each connection is a task of its own, pinned to the workers in
turn (`spawn(connection(...), { worker })`), when `TcpListener.workers()` is above 1. In a
program with module state `spreadsConnections()` is false (a constant the compiler knows), only
the one-task accept loop is built, and its connections stay on one worker: a task that touched
module state takes the process-wide module lock at the start of every later poll, so spreading
them would add a lock handoff to every request ([#2726](https://github.com/velt-lang/velt/issues/2726)).
`techempower/server.velt` has no module state; `modlock/server.velt` has (its `module` mode's
`cache`), so both its modes take the one-task path. Load average 2.4–10.8.

| workers | /plaintext req/s | /json req/s | modlock `module` req/s | modlock `param` req/s |
|---|---:|---:|---:|---:|
| 1 | 58,177 | 56,051 | 27,824 | 26,670 |
| 4 | 113,928 | 116,068 | 26,395 | 25,864 |
| 8 | 121,615 | 117,165 | 30,592 | 31,355 |

Instructions per request (one worker; measured next to other builds):

| /plaintext | /json | modlock `module` | modlock `param` |
|---:|---:|---:|---:|
| 16,793 | 17,130 | 107,345 | 102,493 |

`VELT_RESCUE=0` (no stall monitor) changes these by under 1.5%.

## Against axum and xitca-web

2026-11-11, commit e1757fe41. xitca-web (`techempower/xitca`, release + thin LTO) serves
byte-identical bodies to axum (md5 per route); Velt's bodies are the same, and its `text/plain`
header is `text/plain;charset=UTF-8`. Velt's rows by worker count are in the section above; at
this commit its connections stayed on one worker.

| workers | server | /plaintext req/s | p99 | /json req/s | p99 | /fortunes req/s | p99 |
|---|---|---|---|---|---|---|---|
| 1 | Velt | 66,317 | 5.87 ms | 54,416 | 6.17 ms | 50,664 | 7.25 ms |
| 1 | Velt std | 57,821 | 5.95 ms | 53,198 | 8.40 ms | 47,304 | 8.47 ms |
| 1 | axum 0.8 | 76,745 | 5.21 ms | 75,475 | 5.96 ms | 59,618 | 5.72 ms |
| 1 | xitca-web | 92,639 | 4.03 ms | 84,403 | 5.80 ms | 63,287 | 5.67 ms |
| 4 | axum 0.8 | 159,613 | 3.78 ms | 151,363 | 4.15 ms | 111,664 | 4.18 ms |
| 4 | xitca-web | 161,422 | 5.85 ms | 195,372 | 5.06 ms | 133,735 | 3.32 ms |
| 8 | axum 0.8 | 153,140 | 4.48 ms | 129,522 | 5.55 ms | 107,644 | 6.45 ms |
| 8 | xitca-web | 155,780 | 7.15 ms | 157,222 | 6.79 ms | 124,141 | 9.18 ms |

Instructions per request (one worker):

| server | /plaintext | /json | /fortunes |
|---|---|---|---|
| Velt | 15,248 | 15,912 | 37,885 |
| Velt std | 13,897 | 16,544 | 36,699 |
| axum 0.8 | 13,189 | 13,631 | 41,779 |
| xitca-web | 9,496 | 9,885 | 37,981 |

Per core, Velt costs about what axum costs: 14–16k instructions per request against axum's
13–14k on `/plaintext` and `/json`, and fewer on `/fortunes` (single-pass escaping). xitca-web
needs about a third fewer on the small routes. With 4 workers Velt reaches about 114k req/s on
`/plaintext` (section above), against 160k for axum and xitca-web.

## Middleware and soak

`middleware/server.velt`: 0, 1 or 3 middleware of the `next` shape in
[#2726](https://github.com/velt-lang/velt/issues/2726), called through a function value; the
innermost `next` reads `req`. 4 workers, 2026-11-11, commit e1757fe41, load 5.1–5.4.

| middleware | instructions per request | req/s | p99 | peak RSS |
|---|---|---|---|---|
| 0 | 15,363 | 76,766 | 4.68 ms | 19 MiB |
| 1 | 109,020 | 38,775 | 9.08 ms | 20 MiB |
| 3 | 198,611 | 28,804 | 12.02 ms | 24 MiB |

The first middleware adds 93.7k instructions per request and each further one 44.8k: the per-call
copy of what `next` captured (the request).

Soak (`middleware/run.sh`: 100k requests to 3 middleware, 4 workers, 64 connections, RSS every
10k): flat by the script's rule (the second half's growth over the first half's peak, against a
bound of 256 bytes per request) in three runs, ending at 13–23 MiB. RSS grows in steps of a few
MiB over the first ~50k requests (the allocator's heaps); 300k-request runs level off at 13–20
MiB. There is no per-request leak.

## Lessons

- **A started promise stays on its task.** Handing an already started promise to `spawn` does
  not move it to a new task; each connection must be spawned from the direct call
  (`spawn(connection(...))`) to run on another worker.
- **Module state keeps a server on one worker** until the module lock is replaced
  ([#2726](https://github.com/velt-lang/velt/issues/2726)); pass such state to the handler as a
  captured value instead.
- **Leave out the branch a constant rules out.** velt_opt's inliner has one growth budget for
  the whole program; a second instance of the connection state machine in a branch that never
  runs used it up before the handler's loop was inlined, so `spreadsConnections()` is a
  compile-time constant and the other branch is not built.
- **A client on the same machine inflates p99.** With as many server workers as cores plus the
  load generator's threads, workers get descheduled and their connections stall for a
  scheduler slice; fewer workers cut the tail at the same throughput.
