# `velt dev`: save → first response

`cargo test --release -p veltc --test reload -- --ignored --nocapture`
(`bench_save_to_first_response` in `crates/veltc/tests/reload.rs`):
- start `velt dev` on `tests/reload/hello_server/1`;
- 10 times: rewrite `main.velt` with a new body string, then poll `GET /` every 1 ms until the
  new body arrives;
- reported: the time from the write to that response (median, min–max).

It includes the watcher's 30 ms settle delay (`crates/veltc/src/dev/watch/mod.rs`), the front
end, JIT or link, and, for a restart, stopping the old version and starting the new one. Three
runs: a body edit in the JIT host (a hot swap: only the changed functions are compiled and the
state is kept), a body and `main` edit in the JIT host (a restart), and a body edit with
`--exe` (a new executable every time).

All three runs on 2026-10-01, compiler commit not recorded:

| run | Apple M4, macOS 26.6 (load 9–17) | Linux x86_64, 4 vCPUs (load ≈ 2.5) | Windows 11, i9-12900HK (shared) |
|---|---|---|---|
| JIT, body edit → **hot swap** | **56.7 ms** (53.4–68.0) | 56.1–59.8 ms | **63.9 ms** (54.9–68.7) |
| JIT, body + `main` edit → restart | 90.9 ms (84.1–98.2) | 92.8–94.8 ms | 378.1 ms (335.5–443.3) |
| `--exe`, body edit → restart | 419.1 ms (371.8–427.4) | 194.8–238.4 ms | 2614 ms (2287–3369) |

(Linux: two runs each, medians shown as a range.)

- A hot swap has no process to start and no program to stop: what is left is the settle delay,
  the front end in the running host, the diff and JIT-compiling the changed functions. The host
  compiles while the old version still serves, so this adds latency but no downtime.
- After a restart, `velt dev` starts the next host together with the next reload request
  (`SPECULATE` in `crates/veltc/src/dev/supervisor.rs`), so a restart does not run the front end
  twice in a row. Not on Windows: there a second host compiling beside the running one made hot
  swaps about 4× slower and restarts no faster.
- Starting a host and stopping the old version takes about 25 ms on macOS and about 150 ms on
  Windows, where process creation is slower.
- `--exe` pays for a link and for the first start of a new executable: macOS's first-launch check
  (200–600 ms, more under load; the Developer Tools setting in
  https://veltlang.com/docs/tooling/platforms/ removes it) and, on Windows, Defender's on-access
  scan (a freshly linked hello world starts in 1370–1500 ms the first time, 20–85 ms after that).
  Excluding the target directory from real-time scanning should remove the latter (not
  measured).
- No connection is refused during a reload (the reload goldens' probe checks it in both modes).

## By phase, 2026-12-24

`node bench/reload/measure.mjs --velt target/release/velt` (its header says what the programs and
the edits are): the median time in ms from writing the file until the running program shows the new
code, and what `velt dev -v` says each phase took. Main e4593ea1c6, release `velt`, Linux x86_64, 4
vCPUs, nothing else running, `VELT_DEV_WARM=1`; 5 saves each (`large`, `views` and `app`: 3) after a first
one that isn't counted. The phases left out (interfaces, verify, optimize) are what a row lacks to its
sum: 6 to 140 ms. "Outside the phases" includes, before a cold build, what the warm front end took
until it gave up.

| Program (lines) | Edit | Visible | sema | lower | jit | parse | outside the phases | Front end |
|---|---|---:|---:|---:|---:|---:|---:|---|
| loop (20) | same length | **351** | 256 | 27 | 18 | | 44 | warm |
| | other length | 1278 | 915 | 95 | 47 | 19 | 177 | cold |
| | constant | 1275 | 951 | 99 | 37 | 19 | 143 | cold |
| | constant with an array | 1215 | 921 | 100 | 36 | 18 | 114 | cold |
| server | same length | **1094** | 804 | 100 | 80 | | 89 | warm |
| | other length | 4015 | 2190 | 910 | 180 | 137 | 487 | cold |
| | constant | 3542 | 2092 | 799 | 173 | 122 | 253 | cold |
| | constant with an array | 3758 | 2111 | 872 | 171 | 131 | 364 | cold |
| large, 50 modules (11,800) | same length | **733** | 552 | 55 | 43 | | 69 | warm |
| | other length | 2803 | 1681 | 476 | 111 | 67 | 385 | cold |
| | constant | 2817 | 1854 | 485 | 119 | 73 | 205 | cold |
| | constant with an array | 3065 | 2049 | 532 | 139 | 69 | 184 | cold |
| views, 50 modules of components (4,700) | same length | 3176 | 1426 | 520 | 941 | 50 | 167 | cold |
| | other length | 3139 | 1377 | 521 | 899 | 51 | 221 | cold |
| | constant | 2812 | 1272 | 458 | 823 | 47 | 152 | cold |
| | constant with an array | 3090 | 1387 | 484 | 986 | 47 | 122 | cold |
| app, 20 packages of components with their own JSX (9,900) | same length | 4685 | 1670 | 1026 | 1491 | 72 | 286 | cold |
| | other length | 4358 | 1661 | 874 | 1421 | 66 | 218 | cold |
| | constant | 4199 | 1578 | 858 | 1409 | 62 | 159 | cold |
| | constant with an array | 4752 | 1772 | 917 | 1661 | 71 | 206 | cold |

- One kind of edit takes the warm front end: the same length, in a function with a name. A
  component is an arrow function given to a call at module level, which never does.
- A warm save's sema is 22 passes over the whole program and the std code it uses: 211 of 270 ms for
  the 20 lines of `loop`, in one save with `VELT_SEMA_TIMINGS=1`.
- `views` spends eight times as long in the JIT as `large`, which has more than twice its lines, and
  `app` more: the fingerprints spell the type of the whole module state, which holds every
  component. At 100 modules (`--features 100`) that alone is 5.4 s of a save.

## Every kind of edit, 2026-12-25

From writing the file until the running program shows the new code, median of 5 in ms: `loop` and `app` of
`measure.mjs`, `velt` in release, Linux x86_64, 4 vCPUs, nothing else running. "All open parts" is batch 8
with #7018, #7187, #6969, #7257, #7289, #7222, #7227, #7194 and #7318 merged.

| Program | Edit | main, 24 Dec | batch 8 (77c93750f8) | with all open parts | to 30 ms |
|---|---|---:|---:|---:|---:|
| one file, 20 lines | text or number in a function, same length | 316 | 234 | **28** | reached |
| | the same, longer | 988 | 256 | **27** | reached |
| | a line added | 933 | 235 | **189** | 159 |
| | a number constant | 824 | 884 | **187** | 157 |
| | an object constant | 843 | 844 | **194** | 164 |
| | a field added to a type | 924, restarts | 880, restarts | **981, restarts** | 951 |
| 20 packages, 9,900 lines | text or number in a component, same length | 3384 | 512 | **133** | 103 |
| | the same, longer | 3395 | 506 | **141** | 111 |
| | a line added | 3472 | 504 | **500** | 470 |
| | a number constant | 3613 | 2145 | **458** | 428 |
| | an object constant | 3812 | 2225 | **481** | 451 |
| | a field added to a type | 3511, restarts | 2619, restarts | **2520, restarts** | 2490 |
| | a file of a package all others use | 3555 | 536 | **124** | 94 |

An edit of a text or a number skips the passes over the whole program, which are 150 of the 189 ms of an
added line in the small program and 350 of 500 in the larger one.
