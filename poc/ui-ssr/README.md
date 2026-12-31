# A UI library for Velt: server rendering and hydration, a study

`app/` is the app (list, detail with late data, form); its pages are in `app/src`. `ui/src` is the library's server half in Velt, `ui/browser` its browser half in TypeScript. [DESIGN.md](DESIGN.md) has the design, the two forms of a component, and what is missing.

```sh
cargo build --release -p velt_support -p veltc && scripts/fetch-zig.sh ~/.velt   # once
. env.sh && velt cache warm && (cd bench/node && npm ci)
app/build.sh && checks/run.sh        # the app, then Chromium against it
```

## Results

Release velt of 437bbfc29c, a cloud machine with 4 virtual cores, Node 22.24, sigx 1.1.4 from npm in its production build. The markup is compared byte for byte before anything is timed (`bench/html_same.sh`; sigx's comments taken out).

**One render**, ms, median of the runs' medians and best of all (`bench/time.sh`, 5 runs; list and small-page of the final build, table and deep-tree of the first milestone)

| | by hand in Velt | this library | sigx on Node | faster than sigx |
|---|---:|---:|---:|---:|
| list page, 100 books, with its data as JSON | 0.033 (0.017) | 0.093 (0.072) | 0.721 (0.508) | 7.7x |
| small-page | 0.0007 (0.0005) | 0.0020 (0.0018) | 0.0101 (0.0076) | 5x |
| large-table-1k | 0.153 (0.117) | 0.361 (0.259) | 4.48 (2.86) | 12x |
| deep-tree | 4.8 (4.0) | 80.7 (69.8) | 560 (503) | 7x |

Instructions a render (`bench/ir.sh`), by hand and this library: list 0.33 M, 1.16 M; small-page 8.9 k, 24.4 k; table 2.08 M, 4.46 M; deep-tree 49 M, 608 M. Node's were not counted.

**The list page over HTTP** (`bench/http.sh 3 2`, two runs, 64 connections)

| | requests/s, 1 thread | p99 | requests/s, 4 threads | p99 | memory after the load, 1 and 4 |
|---|---:|---:|---:|---:|---:|
| this library | 7,225 and 7,653 | 10 to 14 ms | 21,206 and 22,073 | 46 to 56 ms | 17, 28 MB |
| by hand in Velt | 24,592 and 24,707 | 4 ms | 54,190 and 66,685 | 12 ms | 10, 11 MB |
| sigx on Node (1 and 4 processes) | 615 and 804 | 1.0 to 1.6 s | 2,520 and 2,683 | 71 ms | 166, 698 MB |
| a finished page from Node | 10,736 and 18,182 | 6 to 10 ms | 41,583 and 45,482 | 5 ms | 87, 337 MB |

The load generator runs on the same machine. With 4 threads it takes part of the 4 cores, so those rows are too low for all, and Velt's p99 there is partly the wait for a core: with 2 threads on two cores and the generator on the other two it is 10 to 11 ms, at 9,400 to 10,100 requests/s.

**Pages a second without HTTP**, run once, 1 and 4 threads (`main … threads`, `shared`): each thread with its own data 10,875 and 36,435; all with one copy 13,591 and 30,258.

**Many requests at once** (`checks/many.mjs`): 40,000 requests, 200 at once, 400 different pages (a fifth with late data), 1 and 4 threads: none differs from the page made alone. With the page's title put in a module variable on purpose, 5,836 do.

**The browser's script**: 10,261 bytes, 3,910 gzip, for the library and all three pages; the library with an empty page 1,787 gzip.

**Working on it** (`bench/build_rows.sh`, `bench/dev_save.py`, run once)

| | time | memory |
|---|---:|---:|
| `velt check`, one page changed | 0.50 s | 236 MB |
| `velt build`, one page changed | 1.5 s | 326 MB |
| `velt build --release`, one page changed | 7.5 s | 611 MB |
| the browser's script | 0.03 s | |
| `velt dev`: a save until the server answers with it, median of 9 | 41 ms | 563 MB with the server |

Where Node is ahead: building its server takes 0.03 s, against 7.5 s for the release build.
