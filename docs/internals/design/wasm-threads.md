# Threads in WebAssembly

Status: proposed. Issue: ISSUE.

## Summary

A Velt program built for a JavaScript host can run on several threads: `spawn`, a task pinned with
`spawn(task, { worker })`, `parallel` loops, `shared`, `Atomic`, `Mutex`, `RwLock` and channels
mean what they mean natively. The executor is the native one. A build for threads swaps the parts
of std that talk to the operating system for ones made of WebAssembly's own instructions, and the
JavaScript glue starts the threads as Web Workers. A build for one thread is not touched: it
loads the same files and gives the same module as without this feature.

## Motivation

A program that draws at 60 pictures a second has 16 ms for each. Work of a few hundred
milliseconds (building a mesh, decoding a picture) stops the picture when there is one thread, and
the machine's other cores stay idle.

## Design

### Where the program runs

**The whole program runs in Web Workers; the page's own thread runs no Velt code.** A browser
forbids that thread to block, and a lock held by another thread is a reason to block that no
program can rule out. In a worker every thread may wait, so `Mutex` and the heap need no second
form.

| Thread | Runs | When it has nothing to do |
|---|---|---|
| The page | the glue: makes workers, prints, hears the end | its event loop |
| Worker 0 | `main`, tasks, every host function | its event loop, in turns (as one thread does) |
| Workers 1 to n-1 | tasks | spins up to 50 µs, then `memory.atomic.wait32` |
| The monitor | starts workers on demand, moves tasks off a busy one | `memory.atomic.wait32` |

A canvas goes to worker 0 as an `OffscreenCanvas`, and the page forwards input and sizes as
messages. The other choice, `main` on the page and only spawned work in workers, is not offered:
a lock taken in `main` would have to spin while a worker holds it.

### A turn of the host and a wake from a worker

Worker 0 keeps the turns of [cloudflare-workers.md](cloudflare-workers.md): promises, timers and
pictures reach a worker only while its thread is in its event loop. Its wait has two stages:

1. With other workers awake it spins on its park word (`sched_spin.velt`, 2 to 50 µs, adaptive),
   so the answer of a helper is taken without leaving the turn.
2. Then it returns to the host with its park word still up. Another worker's wake sets a word of
   its reactor and notifies it; the glue waits on that word with `Atomics.waitAsync` and calls the
   next turn. A timer or a settled promise calls it as well.

A lock is different: a thread that finds one held sleeps in `memory.atomic.wait32`, worker 0 too,
as the holder lets go within microseconds.

### What each platform rule becomes

| Rule of the platform | How it is met |
|---|---|
| Shared memory needs a maximum | 2 GiB, half of it and so on where the engine refuses to reserve that. Past it an allocation fails as natively: `out of memory`, exit code 101 |
| Atomics and bulk memory in every object | `opt` and `llc` get `+atomics,+bulk-memory`. Of wasi-libc only `memcpy`, `memmove`, `memset`, `memcmp` and `memchr` are linked, which use neither; the linker refuses any object that would not be safe |
| A stack and thread-local values for each thread | LLVM's `thread_local`, the linker's `__wasm_init_tls`; std allocates 8 MiB of address space for each thread, whose pages take memory when touched |
| Waiting | `memory.atomic.wait32` and `memory.atomic.notify`, as `velt_wasm_*` externs |
| A heap for several threads | an allocator in Velt (below) |
| A page without isolation | runs the same module in worker 0 alone, `workerCount()` 1 |
| `performance.now()` starts at 0 in each worker | the glue adds the difference of `timeOrigin`, so deadlines agree |

Sharing memory between workers needs the page to be cross-origin isolated: the headers
`Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`. The
glue asks `crossOriginIsolated`. A shared `WebAssembly.Memory` can be made without isolation, only
not sent to another worker, so one module serves both pages.

### The heap

`std/lang/hooks/heap_threads.velt` replaces wasi-libc's allocator, which is made for one thread. A
thread owns spans of 64 KiB (512 KiB for blocks above 1 KiB) of one size class each; it takes and
gives back its own blocks without an atomic instruction. A block freed by another thread goes on a
stack of its owner's. Spans and large blocks come from one list of free runs under a lock, and that
list from `memory.grow`, at least 4 MiB at a time. The module defines `malloc` and the rest, so
std's `declare c` of them use the same heap.

### How many workers

`runVelt(source, { workers })`, else the browser's `navigator.hardwareConcurrency`, 16 at most.
The page makes them while `main` already runs, and a start of a thread takes one that is ready. A
task pinned to a worker that is not ready yet waits for it, as natively.

### Ends

- **A promise** of a task on another worker settles through shared memory, as natively. A
  *host's* promise belongs to worker 0.
- **A panic**, `process.exit` or an uncaught error on any thread prints its message, then the
  glue tells the page, which stops every worker and settles `runVelt` with the exit code.
- **A trap** (a stack overflow, an `unreachable`) or a worker that fails to load ends the program
  in the same way, so no page waits for ever.

### What is refused

A host function (`declare host`), a `HostRef` and std's `fetch` belong to worker 0. A call on
another worker stops the program:

```text
panic: host function gpu.draw is called off worker 0, which alone may call the host's functions:
give its task to worker 0, spawn(task, { worker: 0 })
```

This cannot be a compile error: which worker runs a function is known only when it runs.

## Compilation

The build's target is `wasm32-unknown-unknown-threads` inside the compiler, so every cache keyed by
a target keeps the two apart. It adds the import condition `threads`, which only
`std/imports.velt` names:

| Import | Variant |
|---|---|
| `#reactor`, `#word-wait`, `#sched-os` | waits and wakes on a word of memory |
| `#sched-thread` | asks the glue for a thread |
| `#host-away` | worker 0 parks in its host's event loop |
| `#heap-c` | the allocator above |
| `#stdout-sys`, `#stdout-buffer`, `#sched-output`, `#panic-line` | the native ones: a buffer per thread |

`crates/velt_codegen_llvm/src/llc.rs` adds the features, `crates/velt_link/src/wasm.rs` the
linker's arguments and `crates/veltc/js/velt_threads.mjs` is the glue, a file beside the one-thread
glue it imports.

## Runtime cost

COST

## Alternatives considered

- **Threads in every module.** One build for all pages, but reference counts and locks become
  atomic instructions in programs that never start a thread.
- **`postMessage` to wake worker 0.** Works in every browser, but the waking thread needs a call
  into JavaScript, and `Atomics.waitAsync` is in every current one (Chrome 90, Safari 16.4,
  Firefox 145).
- **wasi-libc's own threads build.** Its `malloc` has one lock for all threads, and the toolchain
  would ship a second C library.

## Limitations

- WebAssembly has no way to run host functions of one thread's JavaScript values on another.
- The depth of a thread's stack is not checked: an overflow of the stack in linear memory is
  caught only for the first thread. The engine's own limit on nested calls comes first in the
  programs measured.

## Not yet implemented

- How a program asks for threads (an option of the build).
- `process.env` changed on one thread is not seen on another.
- std's prebuilt objects for this target; each build compiles the executor.
- WASI: `wasm32-wasip1-threads` with `wasi_thread_spawn`.
