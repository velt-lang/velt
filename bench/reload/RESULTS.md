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
  (`AHEAD_AFTER_A_RESTART` in `crates/veltc/src/dev/supervisor.rs`), so a restart does not run the front end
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

## Which values a changed constant makes again, 2026-12-25

What a reload pays to find the module-level values made of a changed one. A program notes while its
initializers run what each reads (`crates/velt_codegen_cl/src/dev/notes.rs`); the search through
the initializers' code before it is in the first row.

| Program | Edit | Asking | The whole save |
|---|---|---:|---:|
| 33,273 functions, by the search | an object constant | about 100 s | 151 s, restarted |
| the same, by the notes | the same | (in the save) | 13.9 s, state kept |
| 30,000 functions, 1,500 values that ran 100 each (`made_of_at_size`) | 1 function changed | 1.9 ms | |
| the same | all 30,000 changed | 4.3 ms | |

Linux x86_64, 4 vCPUs; the saves with a release `velt`, `made_of_at_size` with the dev profile. Of the
13.9 s, 5.7 s lower every function again and 4.1 s compare the whole program. `velt run` and
`velt build` have none of it: three programs are the same bytes before and after, in both profiles.

## A literal constant, 2026-12-25

`const DOT: f64 = 24.0` edited in the program of 33,273 functions, with the branches of #7222, #7227,
#7202 and #7194 merged; a release `velt`, Linux x86_64, 4 vCPUs, one save each way.

| | The whole save | check | lower | jit |
|---|---:|---:|---:|---:|
| checked cold | 36.0 s, 36.6 s | 26.3 s | 5.7 s | 1.4 s |
| checked warm, with the code that names it | 3.9 s, 4.1 s | 2.8 s | 0.6 s | 0.2 s |

## An edit of `main` in a server, until the program runs it

`bench/reload/restart_rows.velt`, 2026-12-28: a small server with `http-server`, release compilers, 5 rounds
in turn, milliseconds, median (least to most). "Before" was run twice, as a control. "After": the next
version starts beside the running one for a save that changes what `main` ran and something else too.

| | before | before, again | after |
|---|---:|---:|---:|
| **Linux x86_64, 4 vCPUs** | | | |
| a handler's code | 100 (89-107) | 92 (87-118) | 101 (89-114) |
| `main` alone | 2305 (1827-2602) | 2004 (1922-2745) | not started beside |
| `main` and a class | 4080 (3578-5188) | 4398 (3736-5500) | 2579 (2271-3223) |
| **The same on 2 of its cores** | | | |
| `main` and a class | 5567 (4776-5854) | 5478 (4423-5737) | 3472 (2684-3828) |
| **Windows, GitHub's runner, 4 vCPUs** | | | |
| a handler's code | 188 (185-219) | 187 (182-192) | 190 (185-207) |
| `main` alone | 2887 (2790-3279) | 2833 (2792-2864) | not started beside |
| `main` and a class | 5379 (5306-6073) | 5356 (5258-5392) | 3631 (3567-4232) |

An edit of `main` alone was tried with the next version beside too: 2253 on Linux and 2921 on Windows, no gain.
The running version tells that restart in 0.1 to 0.3 s, from the check it keeps.
