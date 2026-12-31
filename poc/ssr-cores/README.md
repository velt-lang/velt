# Server rendering on every core

How fast are pages rendered on 1 to 4 cores, and what holds them back? Three pages written by hand
(`render/pages.velt`: 1 KB; a table of 1,000 rows, 217 KB; a deep tree, 52 KB) from typed data, with
one string builder a request, and their twins in Node and Rust. Every page is the same bytes in all
three (`check.sh`, and `http/rows.py` before it times a server).

**Rendering scales 3.9 times on 4 cores as long as no text of shared data is counted.** A string's
reference count is atomic. `escapeHtml(s)` returns `s` when there is nothing to escape, and storing a
field in a props object copies it: each is an atomic add and an atomic subtract on a word that every
core uses. On a page that shows the same rows each time, four cores then do less than one.

## Rules for a library

1. Put a text of the data into the page without storing or returning it: ask `plain(s)`
   (`render/plain.velt`), then append it. 1.4 to 1.8 times as fast on one core too.
2. A component is a function that takes the data and writes to the builder. No copies of its strings
   in props objects, lists or closures.
3. A request handler captures `shared(...)` values only: it gets a deep copy of anything else, for
   each request.
4. No data in module variables: requests queue for the lock that guards them.
5. A store is an `Atom` in a field of a shared object; `read` counts nothing. Rows that change often
   have an `Atom` each. No `Mutex` around a render.
6. Pages that compute for milliseconds hold back the other connections of their worker.

## Machine and method

Linux x86_64 virtual machine, 4 cores (Intel Xeon, 2.30 GHz), 15 GB; Velt main 437bbfc29c, laid out by
`scripts/package.sh --no-bundled-linker` (thin LTO, one codegen unit), `velt build --release`; Node
22.24.0; Rust 1.99.0 with mimalloc and xitca-web 0.8.3; 2026-12-31.

The host now and then gives two of the machine's cores one real core: both threads then run at half
speed with all their CPU time. So runs are short, many and interleaved, and the tables without HTTP
have the best run and, in brackets, the median; `machine/wide` is the control. Each thread is kept on
a core (`render/pin.velt`; `http/rows.py` does it for the servers).

```sh
export VELT_ZIG=$(scripts/fetch-zig.sh ~/.velt)
poc/ssr-cores/build.sh <velt> <out> && poc/ssr-cores/check.sh <out>
python3 poc/ssr-cores/render/rows.py <out> 14 80 machine/wide table/shared/std table/shared/place
```

## 1. Pages a second, no HTTP

`own`: each worker has data of its own; `shared`: all read one `shared<Data>`. `std`: `escapeHtml`;
`place`: looked at in place; `props`: texts stored in a props object first. 10 to 14 rounds of 80 ms.

| page/data/way | 1 | 2 | 3 | 4 | 4 / 1 |
|---|---:|---:|---:|---:|---:|
| machine/wide | 543,742 (540,841) | 1,089,932 (1,065,704) | 1,632,033 (1,626,742) | 2,177,294 (2,019,720) | 4.00 |
| table/own/std | 11,753 (11,693) | 23,398 (23,049) | 35,194 (34,667) | 46,553 (46,226) | 3.96 |
| table/shared/std | 11,760 (11,663) | 19,814 (16,691) | 25,211 (23,147) | 32,232 (29,543) | 2.74 |
| table/shared/place | 21,501 (21,385) | 42,486 (41,507) | 63,516 (58,394) | 83,825 (75,803) | 3.90 |
| table/own/props | 11,142 (10,846) | 22,004 (17,014) | 32,781 (23,917) | 43,903 (30,848) | 3.94 |
| table/shared/props | 11,134 (11,057) | 20,717 (18,064) | 27,103 (22,776) | 31,845 (28,783) | 2.86 |
| tree/own/std | 42,106 (41,844) | 84,135 (83,140) | 125,860 (122,914) | 167,228 (165,027) | 3.97 |
| tree/shared/std | 43,898 (43,490) | 62,608 (46,676) | 87,896 (74,999) | 101,751 (81,237) | 2.32 |
| tree/shared/place | 76,978 (75,941) | 152,836 (150,740) | 231,156 (226,332) | 303,235 (300,893) | 3.94 |
| tree/shared/props | 35,503 (35,283) | 55,679 (54,318) | 79,918 (77,502) | 104,314 (101,602) | 2.94 |
| small/shared/std | 3,139,304 (3,109,040) | 5,491,703 (4,418,222) | 7,147,614 (6,094,337) | 10,116,001 (9,168,781) | 3.22 |
| small/shared/place | 4,796,289 (4,746,100) | 9,597,181 (9,480,032) | 14,461,667 (13,933,960) | 18,982,699 (16,098,425) | 3.96 |
| hot/shared/std | 3,123,078 (3,066,001) | 4,050,239 (2,753,454) | 3,050,362 (2,373,951) | 2,794,266 (2,450,184) | 0.89 |
| hot/shared/place | 4,410,609 (4,282,752) | 8,579,695 (8,378,146) | 13,045,756 (11,781,073) | 17,282,989 (15,598,951) | 3.92 |
| hot/own/props | 2,853,313 (2,795,295) | 5,538,168 (4,763,095) | 6,768,686 (6,127,623) | 11,285,024 (8,234,328) | 3.96 |
| hot/shared/props | 2,886,656 (2,841,258) | 3,574,502 (2,369,018) | 2,357,390 (1,569,039) | 1,748,893 (1,502,822) | 0.61 |
| rust/table | 13,421 (13,282) | 27,066 (26,477) | 39,895 (35,669) | 53,660 (53,176) | 4.00 |
| rust/tree | 121,280 (120,454) | 240,041 (237,255) | 363,751 (345,770) | 485,483 (479,755) | 4.00 |
| rust/small | 3,500,260 (3,454,153) | 6,959,614 (6,886,485) | 10,445,886 (10,353,140) | 13,939,113 (13,752,634) | 3.98 |

`hot` is the small page with the same three rows every time. The count is the cause: without it
(`place`) the pages scale, and with it but with data of each worker's own (`own`) they scale too.
Node on one thread, the page written out as bytes, median of 5 (`node/pages.mjs bench`): small
725,251, table 2,125, tree 12,083.

## 2 and 3. Behind HTTP

`fast` is `serveHttp`, `web` is `serve`; `rust` is xitca-web, `node` is `node:http`, with `cluster` above
one process. 64 keep-alive connections, requests/s best (median) of 3 to 5 rounds, latency in µs
(median of the rounds), CPU of the server a request in µs, user + system.

| page | server | workers | requests/s | p50 | p99 | CPU |
|---|---|---:|---:|---:|---:|---:|
| table | fast/place | 1 | 8,788 (8,625) | 7,468 | 7,722 | 74.0 + 37.0 |
| table | fast/place | 3 | 30,641 (23,931) | 3,248 | 4,288 | 89.8 + 29.3 |
| table | fast/std | 1 | 7,388 (6,175) | 10,372 | 10,598 | 129.6 + 33.8 |
| table | fast/std | 3 | 14,794 (13,394) | 4,072 | 7,022 | 181.4 + 39.7 |
| table | rust | 1 | 7,631 (6,500) | 8,928 | 10,358 | 101.3 + 49.1 |
| table | rust | 3 | 16,103 (15,688) | 3,772 | 5,282 | 142.4 + 36.7 |
| table | node | 1 | 1,094 (1,062) | 51,208 | 58,098 | 753.3 + 228.5 |
| table | node | 3 | 3,806 (2,866) | 18,418 | 47,308 | 785.1 + 203.0 |
| tree | fast/place | 1 | 29,756 (27,006) | 2,152 | 2,562 | 18.5 + 15.1 |
| tree | fast/place | 3 | 100,738 (88,681) | 642 | 1,092 | 22.3 + 9.9 |
| tree | fast/std | 1 | 22,634 (21,378) | 3,082 | 3,192 | 30.9 + 15.2 |
| tree | fast/std | 3 | 57,481 (56,406) | 1,172 | 1,928 | 42.5 + 14.4 |
| tree | rust | 1 | 30,531 (29,738) | 2,132 | 2,258 | 14.7 + 15.6 |
| tree | rust | 3 | 116,044 (105,881) | 568 | 1,102 | 18.4 + 9.0 |
| tree | node | 1 | 5,638 (5,494) | 10,782 | 24,488 | 154.7 + 26.6 |
| tree | node | 3 | 16,531 (15,856) | 3,278 | 14,938 | 154.5 + 22.5 |

The small page, server on two cores and generator on the other two:

| server | workers | requests/s | p50 | p99 | CPU |
|---|---:|---:|---:|---:|---:|
| fast/place | 1 | 109,408 (98,871) | 642 | 868 | 2.7 + 7.6 |
| fast/place | 2 | 299,542 (215,921) | 308 | 462 | 2.9 + 6.0 |
| web/place | 1 | 90,017 (82,933) | 758 | 1,072 | 4.5 + 8.0 |
| web/place | 2 | 215,471 (176,988) | 348 | 578 | 4.5 + 6.4 |
| rust | 1 | 86,579 (54,883) | 1,108 | 1,302 | 3.7 + 11.5 |
| rust | 2 | 311,688 (256,292) | 248 | 452 | 2.4 + 5.6 |
| node | 1 | 39,233 (38,529) | 1,582 | 2,968 | 13.8 + 11.9 |
| node | 2 | 92,062 (74,733) | 842 | 1,508 | 14.5 + 11.3 |

**What this machine can't show:** the small page on 3 and 4 workers. One generator core is full at
about 170,000 to 260,000 requests/s (95 to 100% busy), and with four workers none is left for it. Two workers
do more than twice one because a server alone on its core wakes an idle generator core for nearly
every answer, which is dear in a virtual machine: read the CPU a request, not the factor. The user part of
it stays the same from 1 to 2 workers (2.7 and 2.9 µs; 4.5 and 4.5).

Where a small page's time goes (`http/parts.py`, one worker, 10.0 µs a request with `fast`, 11.6 with
`web`): the kernel's write 6.8 µs (3.9 of it waking the client, which is on the same machine), its
read 0.6, waiting for input 0.2; the page itself 0.33 (escaping 0.11 of it); connection, handler and
scheduler 0.8; writing the head 0.25; parsing 0.14; the heap 0.09. `web` adds 0.43 for `Request`,
`Response` and `Headers` and 0.26 of heap.

Data that isn't `shared` (3 rounds, `/small`, requests/s best):

| the handler reads the data from | 1 worker | 3 workers |
|---|---:|---:|
| a captured `shared(...)` | 200,438 | 169,988 (the generator is full) |
| a captured plain object: copied for each request | 12,817 | 30,300 |
| a module variable: behind the module lock | 202,971 | 46,008 |

With the tree page: 30,367 to 109,354, 9,358 to 22,775, and 29,158 to 22,988.

### Connections that stay on a worker, or move

`move/server.velt`, a small server on `velt/net`: connections pinned to workers in turn (as the HTTP
server does), free to move at each wait, or pinned with each render a task of its own. 3 workers, 48
connections, requests due at random times at a fixed rate, one in 50 taking about 7 ms. Small pages:

| rate | way | p50 µs | p99 µs | p99.9 µs |
|---|---|---:|---:|---:|
| 6,000/s | pinned | 62 | 15,718 | 28,875 |
| 6,000/s | move | 57 | 7,957 | 16,747 |
| 6,000/s | a task a render | 60 | 14,473 | 27,332 |
| 12,000/s | pinned | 3,767 | 50,623 | 74,302 |
| 12,000/s | move | 925 | 23,020 | 35,333 |
| 12,000/s | a task a render | 3,030 | 48,637 | 64,570 |
| 60,000/s, small pages only | pinned | 28 | 100 | 225 |
| 60,000/s, small pages only | move | 18 | 52 | 220 |
| 60,000/s, small pages only | a task a render | 28 | 107 | 335 |

Pinning leaves work waiting behind a slow page while another worker has time. At 16,000/s all three
are past what the machine can do and none is better. A task for each render doesn't help: it costs
0.4 µs, and its answer goes back to the pinned connection.

### The same in the HTTP server

A trial: `VELT_SERVE_TASKS=move` starts a connection's task without pinning it (`accept.velt`; not for a
server with `maxConnections`). It still starts on the worker that accepted it. 3 workers, rates as
above, 48 connections, `fast/place`, medians of 4 or 5 rounds:

| load | tasks | p50 µs | p99 µs | p99.9 µs |
|---|---|---:|---:|---:|
| 6,000/s, 1 slow in 50 | pinned | 55 | 13,750 | 18,888 |
| | move | 48 | 6,070 | 11,065 |
| again | pinned | 58 | 9,678 | 14,592 |
| | pinned, no monitor | 48 | 13,352 | 18,088 |
| | move | 52 | 5,438 | 10,342 |
| | move, no monitor | 48 | 10,832 | 14,732 |
| 12,000/s, 1 slow in 50 | pinned | 2,407 | 38,870 | 50,465 |
| | move | 345 | 19,273 | 28,765 |
| 60,000/s, small only | pinned | 28 | 118 | 588 |
| | move | 28 | 108 | 318 |

The gain is the scheduler's monitor (`VELT_RESCUE=0` turns it off): it moves what waits behind a worker
that has been in one poll for about 2 ms, and may not move pinned tasks. At full load, requests/s best
(median) of 5 or 6 rounds:

| page | tasks | 1 worker | 2 | 3 | p99 at the most workers |
|---|---|---:|---:|---:|---:|
| tree | pinned | 28,788 (28,388) | 59,467 (58,175) | 97,954 (91,279) | 938 |
| tree | move | 28,721 (28,529) | 58,267 (53,942) | 93,608 (89,592) | 1,238 |
| small | pinned | 113,617 (96,173) | 264,633 (251,764) | | 368 |
| small | move | 110,138 (104,798) | 257,475 (246,819) | | 460 |

A waiting request takes 16.3 KB either way.

## 4. A store that all read and some write

The small page from a store, no HTTP, 6 to 8 rounds of 80 ms, best run at 1 and 4 workers:

| store | no writes | 1 write in 10,000 | 1 write in 100 |
|---|---:|---:|---:|
| `shared<Data>`, never written | 4.77 M → 17.91 M | | |
| `Mutex` | 4.57 M → 1.53 M | 4.57 M → 1.60 M | |
| `RwLock` | 4.51 M → 17.44 M | 4.48 M → 10.17 M | 4.43 M → 4.35 M |
| `Atom` of all the data, `read` | 4.65 M → 17.86 M | 4.47 M → 16.53 M | 1.09 M → 1.17 M |
| the same, `load` (one count a request) | 4.52 M → 9.18 M | 4.33 M → 9.33 M | 1.12 M → 1.21 M |
| `Atom` of a list of `shared<Row>` | | 4.05 M → 12.56 M | 2.88 M → 6.03 M |
| an `Atom` for each row | | 4.63 M → 17.40 M | 4.55 M → 16.48 M |
| a copy in each worker, writes sent to all | | 4.66 M → 17.87 M | 4.64 M → 16.02 M |

A write to the first `Atom` copies all 1,000 rows, about 70 µs. The `load` way is what a render needs
that waits half-way, as a `read` callback can't wait: its one count costs about 0.2 µs with four
workers in it, 2% of a small request behind HTTP. A copy in each worker is no faster than an `Atom` a
row, takes the memory once per worker, and lets workers show different states for a moment.

## 5. Streaming

`stream/server.velt`: the page's head at once, the rest when its data is there. With data after 50 ms
the head arrives after 0.17 ms (Node: 0.30) and the end after 50.5 ms. 1,000 waiting requests take 15.8 KB each
(Node: 19.6), 15.3 of them the connection; 4,000 the same. The process has 3.8 MB at its start (Node:
47.4). Resident memory; the kernel's socket buffers come on top.
