# Threads in WebAssembly

Status: proposed. Issue: [#3959](https://github.com/velt-lang/velt/issues/3959).

## Summary

A Velt program built for a JavaScript host can run on several threads: `spawn`, a task pinned with
`spawn(task, { worker })`, `shared`, `Atomic`, `Mutex`, `RwLock` and channels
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
| Atomics in every object | `opt` and `llc` get `+atomics`. Of wasi-libc only `memcpy`, `memmove`, `memset`, `memcmp` and `memchr` are linked, which keep no state; the linker refuses an object that would not be safe |
| A thread hears late that another one grew the memory | "Growth" below |
| A stack and thread-local values for each thread | A block per thread, its address in a WebAssembly global of the thread's instance (`crates/velt_codegen_llvm/src/function/tls.rs`); std allocates 8 MiB of address space for each stack, whose pages take memory when touched |
| Waiting | `memory.atomic.wait32` and `memory.atomic.notify`, as `velt_wasm_*` externs |
| A heap for several threads | an allocator in Velt (below) |
| A page without isolation | runs the same module in worker 0 alone, `workerCount()` 1 |
| `performance.now()` starts at 0 in each worker | the glue adds the difference of `timeOrigin`, so deadlines agree |

### What a page sends

Two headers, with the page and with its worker scripts:

```text
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

They make the page *cross-origin isolated*, without which a browser shares no memory between
workers. The glue asks `crossOriginIsolated`. On a page without them (a static host that can't set
headers, a frame of another site) the program runs all the same, in one worker: `workerCount()` is
1, as natively on a machine with one core. The same module serves both, since a shared
`WebAssembly.Memory` can be made anywhere, only not sent to another worker.

### Growth

An engine keeps each thread's own note of the memory's size. V8 updates it at the thread's next check
for interrupts, at the start of a function or of a loop's round, and for a thread that starts while
another one grows the memory it may never do so (6 of 600 starts in node 22.24, 1 of 600 in 24.24).
Until then a load or a store in the new part works, but the engine stops the program with "memory
access out of bounds" at a `memory.copy`, a `memory.fill`, a wait or a wake, and, in functions its
optimizing compiler has not reached yet, at every atomic operation. `memory.grow` by 0 gives the
thread the size at once.

So the compiler keeps one rule (`crates/velt_codegen_llvm/src/function/growth.rs`): **a thread that has
an address knows a size of the memory that covers it.**

- A growth writes the new size to one word, `velt_memory_pages`, before the thread that grew can give
  out an address in the new part. The word only grows.
- After each atomic operation that can bring an address from another thread, the thread compares that
  word with `memory.size`, its own note, and grows by 0 if its own is less. That is every one
  that gives back a word, in any order (the word may be an address with a tag), and every fence that
  acquires.

It holds by induction. An address reaches a thread through an atomic operation (a lock's, a queue's, a
channel's, or the fence before a value's last owner takes it apart) on a word it already may touch.
What that operation reads was written after the word had the size, so the look after it finds the
growth. Everything the thread then does at that address, with whatever instruction, is inside the
size it knows, and so are all addresses it got earlier. std's executor and locks are made of the same
atomic operations. Three things don't come that way:

- What a starting thread is handed, its stack, its values and its first function's argument: the glue
  grows by 0 before it touches them.
- An address the program hands to a host function: the calling thread knows its size, and JavaScript's
  view of the memory, which has a length of its own, is made after a growth by 0 if it is too short.
- An address in memory the thread added itself: the engine has told it.

Which engines need this: V8 12.4 and 13.6 (node 22 and 24) were seen to. V8 up to 15.6 has the same
code, by its source, so the Chromes with it, up to about 156, likely do; in 15.9 (Chrome 159) a thread
no longer has a copy of its own. Chrome 159, Firefox 162 and WebKit 27.2 run the test of this
(`grows.velt`) right without the look, while node 22 stops in every release run.

A thread whose size stays too small after a growth by 0 asks again each millisecond, and after ten
seconds ends the program with a sentence. No engine tried does that. An address past the memory's real
size is a wrong one, at which the engine stops the thread, or the glue throws a `RangeError`.

### The heap

`std/lang/hooks/heap_threads.velt` (over `heap_spans.velt` and `heap_pages.velt`) replaces
wasi-libc's allocator, which is made for one thread. A thread owns spans of 64 KiB (512 KiB for blocks above 1 KiB) of one size class each; it takes and
gives back its own blocks without an atomic instruction. A block freed by another thread goes on a
stack of its owner's. Spans and large blocks come from one list of free runs under a lock, and that
list from `memory.grow`, at least 4 MiB at a time. The module defines `malloc` and the rest
(`heap_threads_c.velt`), so std's `declare c` of them use the same heap.

In a program that a debug-built `velt` makes, `VELT_DEBUG_ALLOC` changes nothing: this heap always
checks its blocks there (`heap_marks.velt`). What an address is, no block's start, a free block's or
a live one's, stands in a table beside the memory, and a block comes back by one atomic change
there, so of two workers that give the same one back at once, one is told. Memory given back is
filled until it is handed out again. Giving a block back twice, giving back an address where no
block starts, and a byte that changed in between each end the program with a sentence that starts
with `velt heap:` and exit code 134. With `VELT_RC_STATS=1` in `runVelt`'s `env` the end of the
program says how many blocks were made and given back; what C's names take, and the threads'
stacks, are not counted. A program that a released `velt` makes has none of this code.

### The end of a stack

WebAssembly has no protected pages. The first thread's stack lies at the start of the memory, where
running over it traps; the others' lie among the heap's blocks. So every function that keeps locals
in memory reads one byte once it lowered the stack pointer, at address 0 while the pointer is above
the thread's end and at 2 GiB, which the memory never reaches, once it is below
(`crates/velt_codegen_llvm/src/llc/stack_guard.rs`). The thread traps there before the function
wrote anything, and the glue says that the stack ran out. A call back from JavaScript goes on on the
same stack, so the same end holds for it.

The check has no size of frame below which it is left out, and needs none: a size would rest on
engines stopping a recursion of small frames before 8 MiB of them, which they don't. A node worker
goes 71,313 calls deep, 8.7 MiB of 128-byte frames; a worker of Chromium 7,969. Without a branch the
check costs 0.2 % in a program that writes and parses JSON and 1.9 % in one that does nothing but
call. What it does not see is a function that calls nothing, which LLVM lets use 128 bytes below the
pointer without lowering it, and code of the C library and of velt_support. The end is therefore
taken 16 KiB above the last byte of the stack. std's deep walks (`JSON.stringify` with a replacer)
know the thread's end too and stop with their `RangeError`.

### How a program asks

`build: { wasm: { threads: true } }` in the root package's package.velt, or `velt build --target
wasm32-unknown-unknown --threads` (`run` too), which is over the setting. Both make the target
`wasm32-unknown-unknown-threads` inside the compiler; that name is not one for users. Other
builds do not use the setting; `--threads` is an error with every target but
`wasm32-unknown-unknown`. Only the root package's setting counts: a browser build without threads
names, in one note, the dependencies that have it.

### How many workers

`runVelt(source, { workers })`, else the browser's `navigator.hardwareConcurrency`, 16 at most.
The page makes them while `main` already runs, and a start of a thread takes one that is ready. A
task pinned to a worker that is not ready yet waits for it, as natively. `main`,
and a task that waits for a host's promise, stay on worker 0.

### Ends

Without a `write` callback the browser page collects stdout and stderr separately across workers.
Its console prints complete lines as they arrive and the last unfinished line of each stream when
the program ends. A trap's report follows those lines. Node workers write directly to the standard
streams.

- **A promise** of a task on another worker settles through shared memory, as natively. A
  *host's* promise belongs to worker 0.
- **A panic**, `process.exit` or an uncaught error on any thread prints its message, then the
  glue tells the page, which stops every worker and settles `runVelt` with the exit code.
  In node it settles once every worker has stopped: a `process.exit` before that ended a run in some
  thousands with a fault of node's own instead of the program's code.
  A worker may be stopped while it loads, too. So neither velt_threads.mjs nor velt_web.mjs has an
  `await` at its top: node dies (`Check failed: (location_) != nullptr`, `ExecuteAsyncModule`) when a
  worker is stopped just as the `await` of a module it imports is over.
  A page's own `host` module with an `await` at its top can still meet that in node 22 (24 and 26
  don't have it): it waits in the function it exports instead.
- **A trap** (a stack overflow, an `unreachable`) or a worker that fails to load ends the program
  in the same way, so no page waits for ever. Before reporting a trap, the glue resets that
  thread's stack pointer and asks std to write the shared buffer and the thread's own output,
  including a partial line. The wait for the writer is bounded. A second fault leaves the trap
  visible. Bytes another thread still holds privately can be lost. If the trapping thread already
  holds the writer's lock or the wait expires, bytes still in the shared buffer can be lost too.
- **An error of the page**: one its `write` throws, or a start that fails (an object that can't be
  transferred, a host module that throws or rejects, with a reason or without), rejects `runVelt`
  and stops every worker too. So does a worker that ends before the program, in node; a browser
  tells nobody of a worker that closes itself. `workers` is a whole number from 1 to 256, else a
  `RangeError`.
- **An error that rejects `runVelt`** comes from a worker with its kind (`instanceof TypeError`), name,
  message, stack and cause (an `AggregateError` with its `errors`, each of them in the same way), and with
  the fields of its own that a message can carry. One it can't
  (a function, the error itself again) is left out. A value that isn't an error comes as it is, or
  as an error with its text.

### What is refused

A host function (`declare host`), a `HostRef` and std's `fetch` belong to worker 0. A call on
another worker stops the program:

```text
panic: host function gpu.draw is called off worker 0, which alone may call the host's functions:
give its task to worker 0, spawn(task, { worker: 0 })
```

This cannot be a compile error: which worker runs a function is known only when it runs.

### A host package with threads

A host package whose `target` is `wasm32-unknown-unknown-threads` builds programs of several threads
(`velt build --host`, contracts/workers.md). Its build has `velt_threads.mjs` beside the module, and its
entry starts the program with that file's `runVelt`:

```js
import { modules } from "./velt_modules.mjs";

// On worker 0: the host functions, by the packages' modules.
export default async ({ port }, running) => {
  running.then((rt) => { /* rt.memory, rt.enter(f) */ });
  return Object.fromEntries(Object.entries(modules).map(([name, make]) => [name, make({ port })]));
};

// On the page: worker 0 imports this file too.
if (typeof document !== "undefined") {
  const { runVelt } = await import("./velt_threads.mjs");
  const { port1, port2 } = new MessageChannel();
  await runVelt(fetch("./program.wasm"), {
    host: import.meta.url, data: { port: port2 }, transfer: [port2],
  });
}
```

The default export may give a promise (a page's graphics device, a list of files): the program is loaded
and starts once that is fulfilled, and not at all where it is rejected, which rejects `runVelt`.
`tests/host_threads.rs` holds this and what follows.

`running` is a promise of the program as `loadVelt` gives it to an entry of one thread. It is fulfilled
before `main` runs, and what was waiting for it then has run by the time `main` starts; the program needs
the host functions first, so the default export must not wait for it.

- `rt.enter(f)` runs `f`, which calls into the program, on worker 0, and `Deferred` (velt_web.mjs) settles
  there as it does on one thread.
- `rt.depth` is how many calls into the program are under way. A module that has something to do once the
  program is left puts its own function in place of `rt.enter` and looks for 0 after the call: the glue's
  own calls go through it too.
- A panic, a trap or `process.exit` inside such a call ends the program, and `runVelt` on the page is
  fulfilled with its code; an error of the module's own there rejects it, and so does the engine's
  `RangeError` for calls too deep for its own stack.

What such a module may count on:

- It runs on worker 0, a Web Worker: there is no `document` and no event of one. It draws to an
  `OffscreenCanvas` and hears of events by messages, both handed over in `transfer`.
- Its functions are called on worker 0 only; a call from another worker ends the program (above).
- `rt.memory.buffer` is shared: `TextDecoder` and most of the web's functions don't take a view of it, so
  copy first. Another thread may add memory at any time: make the view when it is used.
- On a page that isn't cross-origin isolated, and in a browser without `Atomics.waitAsync`, the program runs
  on worker 0 alone, with the same modules.

### A page with workers of its own

A page may make the workers itself and give each its part of a step, with no task of the program's: each
worker calls the program's exports (`@export`, [c-ffi.md](c-ffi.md)), and they wait for each other with
JavaScript's `Atomics` on a word of their own. The glue's `openVelt` gives such a worker what a thread
needs before it runs any of the program:

| What | How |
|---|---|
| An instance | the same module over the same shared memory, which the page makes |
| The memory laid out, the modules' starts and `main` | by the one worker that opens it with `first: true`, before any other opens it |
| A stack | memory added for it, 1 MiB unless `stack` says otherwise; `__stack_pointer` at its top, `velt_stack_low` above its bottom, so the check of a stack's end holds |
| Thread-local values | a block above the stack with their bytes at a start, its address in `velt_tls_base` |

```js
// The page (cross-origin isolated):
const module = await WebAssembly.compileStreaming(fetch("sim.wasm"));
const memory = new WebAssembly.Memory({ initial: MEMORY_PAGES, maximum: 4096, shared: true });
// Each worker, lane 0 first:
const { exports } = await openVelt(module, { memory, first: lane === 0 });
exports.work(phase, lane);
```

A worker's heap is its own as any thread's is: it begins at the first block it takes. `velt:threads` has
nothing to start here, so `workerCount()` is 1. A panic in an export throws a `VeltExit` in the worker that
called it, and calls too deep for its stack a `WebAssembly.RuntimeError`; the glue sets `__stack_pointer`
back then, so the worker may call again (a call through the glue costs some 25 ns more than one of the
instance's own export). What the function had begun stays as it was. The memory of a worker that ended stays
taken, and a lock it held stays locked: a page ends its workers between steps.

## Compilation

The build's target is `wasm32-unknown-unknown-threads` inside the compiler, so every cache keyed by
a target keeps the two apart. It adds the import condition `threads`, which only
`std/imports.velt` names:

| Import | Variant |
|---|---|
| `#reactor`, `#word-wait`, `#sched-os` | waits and wakes on a word of memory |
| `#sched-thread` | asks the glue for a thread |
| `#sched-park`, `#js-turns` | worker 0 parks in its host's event loop, and its turns run beside other workers |
| `#heap-c` | the allocator above |
| `#stdout-sys`, `#stdout-buffer`, `#sched-output`, `#panic-line` | the native ones: a buffer per thread |

`crates/velt_codegen_llvm/src/llc.rs` adds the features, `crates/velt_link/src/wasm.rs` the
linker's arguments and `crates/veltc/js/velt_threads.mjs` is the glue, a file beside the one-thread
glue it imports.

## Runtime cost

Chromium 159 (V8 15.9), 4 cores, Linux; `bench/wasm_threads/` has the programs and the script.

| Row | 1 worker | 2 | 4 | 8 |
|---|---|---|---|---|
| A Mandelbrot picture, 3200 × 3200, median | 2549 ms | 1290 ms | 663 ms | |
| The same natively | 2450 ms | 1226 ms | 616 ms | |
| Every worker has run a task, after `main` began | 0.7 ms | 9.8 ms | 19 ms | 35 ms |
| The page's process, all workers asleep | 56 MB | 61 MB | 67 MB | 78 MB |

- **Wakes.** A task sent to another worker and awaited takes 5 µs while both are awake and 0.11 ms
  after 5 ms of quiet, when worker 0 sleeps in its event loop.
- **Pictures.** `requestAnimationFrame` on worker 0, 300 pictures at 60 a second: the longest takes
  17.4 ms with one worker, 20.4 ms with three others computing, and 17.3 ms with three others that
  build meshes (growing arrays, strings, copies) until the memory holds 2 GB.
- **Size.** The Mandelbrot program has 311 KB for threads and 237 KB for one (114 and 91 KB
  compressed). Of the 74 KB, 64 KB is the executor's: the monitor (13 KB), the start of workers
  (11 KB), their loop (9 KB), the view of `VELT_SCHED_DEBUG` (6 KB, which a release build could
  leave out), and the locked paths of the rest. Output with a buffer per thread adds 6 KB; the
  allocator is 3 KB smaller than the C library's.
- **The look at the memory's size** is two loads and a compare after an atomic operation. JSON of 4,000
  objects takes 60.8 ms with it and 60.9 without, a tree walked by recursion 22.7 and 23.9 ms, and a
  program of nothing but channels and locks the same on 1, 4 and 8 workers within its spread of 8 %.
  It adds 74 KB to the Mandelbrot program, 8 KB compressed; the size above is from before it.
- **A build for one thread**, native or WebAssembly, generates the same code as without this
  feature: the variants are separate files, which it doesn't load.

The same programs elsewhere (GitHub's runners; the Mandelbrot picture on 1, 2 and 4 workers, then
the longest of 300 pictures with none and with three others computing):

| Browser | 1 | 2 | 4 | Pictures |
|---|---|---|---|---|
| Firefox, Linux, 4 cores | 2238 ms | 1142 ms | 692 ms | 17.2 to 18.8 ms, 18.5 to 21.3 ms |
| Chromium, Linux, 4 cores | 4121 ms | 2094 ms | 1221 ms | 17.4 to 18.5 ms, 18.4 to 19.4 ms |
| Chromium, Windows, 4 cores | 2423 ms | 1258 ms | 727 ms | 18.1 to 18.2 ms, 18.0 to 18.2 ms |
| WebKit, macOS, 3 cores | 4272 ms | 2287 ms | 1524 ms | 22.1 to 22.3 ms, 41.3 to 42.5 ms |
| Firefox, macOS, 3 cores | 4786 ms | 2363 ms | 1600 ms | 21.4 to 24.8 ms, 27.6 to 41.6 ms |

With as many workers as cores nothing is left for the browser's own work: on three cores, four
workers make a picture late now and then.

An atomic instruction costs more than a plain one, so reference counts and locks do too: that is why
threads are a build's choice.

## Alternatives considered

- **All the memory at once**, so that it never grows and no thread is late. It needs no check, but
  Windows counts all of it as used by every such page from its start, and a phone may refuse it.
- **A check before each operation an engine may stop**, a copy, a wait or a wake, in place of the one
  after an address arrives. Those are few in V8's optimized code, but every atomic operation is one in
  its first, and an engine without a memory guard checks each load and store as well.
- **To wait until the engine tells the thread** of a growth: V8 may never do it.
- **Threads in every module.** One build for all pages, but reference counts and locks become
  atomic instructions in programs that never start a thread.
- **`postMessage` to wake worker 0.** Works in every browser, but the waking thread needs a call
  into JavaScript, and `Atomics.waitAsync` is in every current one (Chrome 90, Safari 16.4,
  Firefox 145).
- **wasi-libc's own threads build.** Its `malloc` has one lock for all threads, and the toolchain
  would ship a second C library.

## Limitations

- WASI has no threads: wasmtime removed `wasi-threads` in version 47. A build for
  `wasm32-wasip1-threads` is refused with that reason.
- A loop that runs for seconds in one call stays in V8's first, slower code, which it does not swap
  while a function runs. Work that calls a function or awaits in each round gets the fast code.
- WebAssembly has no way to run host functions of one thread's JavaScript values on another.
- An engine has a limit of its own on nested calls, which may come before the end of the thread's
  stack: the run rejects with its error, and the program can't catch it. In Chrome 159 a debug
  build's `JSON.stringify` with a replacer ends so between 300 and 700 levels; node allows more than
  3,000. A worker of WebKit 27.2 has less room: between 50 and 100 levels in a debug build, between
  100 and 150 in a release build.

## Tests

`crates/veltc/tests/wasm_threads.rs` runs the programs of `tests/wasm_threads/` under node, whose
worker threads stand in for Web Workers. What node can't show, a real browser does
(`tests/wasm_goldens/threads_in_a_browser.rs`): the headers, the one thread of a page without them or
of a browser without `Atomics.waitAsync`, pictures drawn while the other workers compute and in a
loop of yields. Chrome, pinned by `scripts/fetch-chrome.sh`, runs them in the first WebAssembly shard
on Linux; Firefox and WebKit, pinned by `tests/browsers`, in the nightly's `wasm-browsers`.

## Not yet implemented

- `process.env` changed on one thread is not seen on another.
- std's prebuilt objects for this target; each build compiles the executor.

## Appendix: growth seen late

This C program shows what "Growth" describes without any Velt code. One thread runs `grow`, another
`use` with a kind of access; each address `use` gets is in a page `grow` just added. In V8 12.4
(node 22.24) kinds 1, 4 and 5 stop with "memory access out of bounds" now and then, and kinds 2 and 3
too in a thread that started while the memory grew and was not told of it.

```c
// clang --target=wasm32 -O2 -matomics -mbulk-memory -nostdlib -Wl,--no-entry,--shared-memory \
//   -Wl,--import-memory,--max-memory=268435456
#define A(p) ((_Atomic int *)(p))
__attribute__((export_name("grow"))) void grow(int n) {
  for (int i = 0; i < n; i++) {
    int a = __builtin_wasm_memory_grow(0, 1) << 16;
    __c11_atomic_store(A(4096), a, 5);
    while (__c11_atomic_load(A(4100), 5) != a) {
    }
  }
}
__attribute__((export_name("use"))) void use(int kind, int n) {
  int last = 0;
  for (int i = 0; i < n; i++) {
    int a;
    while ((a = __c11_atomic_load(A(4096), 5)) == last) {
    }
    last = a;
    if (kind == 0) *(volatile int *)a = 1;
    if (kind == 1) __builtin_memset((void *)a, 1, n + 300);
    if (kind == 2) __c11_atomic_fetch_add(A(a), 1, 5);
    if (kind == 3) __c11_atomic_load(A(a), 5);
    if (kind == 4) __builtin_wasm_memory_atomic_notify((int *)a, 1);
    if (kind == 5) __builtin_memcpy((void *)a, (void *)2048, n + 300);
    __c11_atomic_store(A(4100), a, 5);
  }
}
```
