# Run-time stress suite

Programs that load the run-time side of Velt for a bounded time and check every result they can
know: the scheduler and its workers (std/lang/hooks/sched*), the reactor (epoll, kqueue, IOCP),
timers, channels, locks and atomics, TCP, HTTP, WebSockets and files (#5071). Each run uses
the checking allocator (`VELT_DEBUG_ALLOC=1`, debug builds) and the leak count
(`VELT_RC_STATS=1`). A run fails when:

- it exits non-zero, or a check fails (`FAIL <program>: …`, exit 1);
- it does not end with its `ok <program>` line;
- it prints a `velt debug-alloc:` report (use after free, a damaged block);
- the leak count does not balance (`blocks A + alloc S == freed F + free T`). There is no leak
  verdict after a caught panic where its frames have no cleanup pads (Windows): std prints
  `rc stats: std caught a panic`, and std's test runner skips the verdict too;
- it does not end within `STRESS_RUN_LIMIT` seconds (a hang, a lost wake-up).

| Program | What it loads |
|---|---|
| `tasks.velt` | spawned tasks on every worker; `Promise.all` / `allSettled` / `any` / `race` with members that throw; cancellation through `AbortSignal` and `taskScope`; abandoned promises; deep await chains |
| `panics.velt` | `catchPanic`, also nested, around tasks on every worker that panic after a yield |
| `sync.velt` | channels between workers (also closed while senders wait), `Mutex`, `RwLock` and `Atomic` under contention |
| `timers.velt` | thousands of `setTimeout` / `setInterval` cleared at random, intervals clearing themselves, timers set from timer callbacks, sleeps racing |
| `tcp.velt` | an echo server under storms of clients: payloads in random pieces, half-closed clients, clients that abort mid-request or leave at once |
| `http.velt` | the HTTP server written in Velt (packages/http-server) under `fetch` storms (GET, POST bodies, aborted requests) and WebSocket echo clients, some vanishing without a close frame |
| `handover.velt` | workers held busy in a poll while spawn storms and due sleeps pile up on them, so the stall monitor (`VELT_RESCUE=1`) hands work to spares and the workers turn lazy again: the shapes of #4168 and #3906 |
| `fs.velt` | files written, read back and removed at once by tasks on every worker: whole, streamed, and through descriptors (reused numbers), a descriptor closed while a read is in flight (Unix) |

## Running it

```sh
tests/stress/run.sh                                  # 20 minutes, debug and release
STRESS_MINUTES=60 tests/stress/run.sh                # the soak
STRESS_ONLY=tcp,timers STRESS_MODES=debug tests/stress/run.sh
pwsh tests/stress/run.ps1                            # Windows
```

The runner builds each program with this checkout's `velt` (`VELT`, default
`target/debug/velt`), then runs them round after round. Each round has a new seed
(`STRESS_SEED`) and the next combination of `VELT_THREADS` (`STRESS_THREADS`, default
`1 2 4 8`) and `VELT_RESCUE` (0 and 1), until `STRESS_MINUTES` pass. `STRESS_SCALE` multiplies
each program's work. A failure is kept in `target/stress/fail/<program>-<mode>-<seed>/`, with its
stdout, stderr and the command that runs it again. The nightly workflow runs the suite on Linux,
macOS and Windows (`only: stress-rt`; `stress_minutes: 60` for the soak) and keeps the failures as
an artifact.

On Windows, each closed client connection holds its port in TIME_WAIT for a minute or two, and
the dynamic port range has 16,384 ports: back to back, the tcp and http programs use them up
(`connect` fails with os error 10048). `run.ps1` waits, at most 5 minutes, before each program
that imports `velt/net` or `velt/http` until fewer than `STRESS_TIME_WAIT_LIMIT` (default 10000)
ports are in TIME_WAIT.

A program runs by itself, too:

```sh
velt build -o /tmp/tcp tests/stress/tcp.velt
VELT_DEBUG_ALLOC=1 VELT_RC_STATS=1 VELT_THREADS=4 STRESS_SEED=17 /tmp/tcp
```

## Writing one

- Its verdict must not depend on timing. Wait for a condition with a deadline only a lost event
  reaches (`until`, `timeout(…, LIMIT)`), never for a fixed time. No check may depend on which of
  two close deadlines comes first.
- Take every random choice from `Rng(seed())` (common.velt), so a failing seed repeats its
  choices. (The threads' interleaving does not repeat; run the seed many times.)
- Close what you open, and don't build closures that refer to themselves: a reference cycle needs
  the cycle collector (#3119), and its leak is not what this suite is for.
- A rejection nothing handles ends the program, as in Node: create a combinator's members just
  before you await it.
- Don't tune a program until it passes. A failure is a bug to file with its seed, unless the
  program asked for something Node wouldn't do either.

## Sanitizers

Velt's run-time is Velt code compiled with the program (std is the runtime). The C runtime
(`crates/velt_support`) is only mimalloc and LLVM's compiler-rt builtins, built by its
`build.rs` with the `cc` crate. Neither backend (Cranelift, LLVM) instruments generated code for
AddressSanitizer or ThreadSanitizer. An ASan build of `velt_support` would therefore check only
mimalloc's own C, not the program's loads and stores, and TSan the same. The checking
allocator, which checks headers, canaries and freed blocks from inside Velt, is what covers
generated code today.

What works without instrumenting the backends is valgrind's memcheck (Linux, and macOS on Intel)
on an uninstrumented program, with mimalloc built to tell memcheck about its blocks
(`MI_TRACK_VALGRIND`; the `cc` crate takes `CFLAGS`, so no source change is needed). Then memcheck
marks memory mimalloc has not handed out as inaccessible, so a read or write of it from generated
code is reported:

```sh
CFLAGS=-DMI_TRACK_VALGRIND=1 cargo build -p velt_support --target-dir target/vg
cp target/debug/velt target/vg/debug/velt     # links the archive next to it
VELT=target/vg/debug/velt STRESS_VALGRIND=1 STRESS_MODES=debug STRESS_RUN_LIMIT=900 \
  STRESS_THREADS="1 2 4" STRESS_MINUTES=30 tests/stress/run.sh
```

`STRESS_VALGRIND=1` runs each program under memcheck with `valgrind.supp` (mimalloc's own start-up
read) and fails a run on any error. Memcheck runs one thread at a time and 10 to 50 times slower,
so it suits a manual run, not the nightly loop. The first such run is in #5071.
