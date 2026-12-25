# The first thread and foreign event loops

Status: partly implemented. Issue: [#2187](https://github.com/velt-lang/velt/issues/2187).

## Summary

Some native code is bound to the process's first thread: a GUI toolkit's calls must be made there,
and its event loop must run there and own the thread while it waits (AppKit's `NSApplication` in
`CFRunLoop`, a Win32 message loop). Other hosts own a thread the same way: a game loop, an
embedding host. Velt gives library authors two generic primitives for this in `velt/task`, and
nothing that names a toolkit: GUI bindings, windows and an application object are packages.

1. **The first thread as a place to run tasks**: `spawn(task(), { on: firstThread })` starts a task
   on the process's first thread, and every `await` in it resumes there; `isFirstThread()` says
   where code runs.
2. **A foreign loop hosting the executor**, in the shape libuv gives its embedders
   (`uv_run(UV_RUN_NOWAIT)`, `uv_backend_timeout`, `uv_backend_fd`): `ForeignLoop.run(loop, wake)`
   hands the first thread to the foreign loop, which calls `ForeignLoop.runReady()` whenever it
   wakes; the executor keeps working meanwhile, and other threads wake the loop through data it
   gave (`ForeignLoopWake`).

## Motivation

A program's `main` starts on the first thread, and a binding can call the toolkit's loop from it:

```ts
// SAFETY: …
unsafe { toolkit_run(); } // never returns while the application runs
```

The loop then runs inside the poll of `main`'s task. The executor's worker on that thread, worker
0, is stuck in the C call: its tasks, timers and sockets wait until the loop returns, and the
toolkit's callbacks run with a task's poll on the stack, so nothing can run the executor from
them. A toolkit's thread is a host's, as a browser's main thread is for a WebAssembly program:
the executor has to run in steps the host drives.

## Design

### The first thread

```ts
import { firstThread, isFirstThread } from "velt/task";

const frame = await spawn(render(scene), { on: firstThread });
```

- The first thread is the one C `main` runs on. `velt_main` marks it before anything else
  (std/lang/hooks/program_thread.velt), and only it starts the executor, as worker 0: a C
  library's thread calling an exported function never becomes worker 0.
- `firstThread` is the only value of `FirstThread`, a struct with no fields: `on` takes nothing
  else, so user code names no worker number. A task spawned `{ on: firstThread }` is pinned to
  worker 0, the same pin as `{ worker: 0 }`: no wake, spread or stall rescue moves it.
- From a C library's thread, `spawn` hands every task to worker 0 already
  (std/lang/hooks/sched_foreign.velt).
- `main`'s own task is not pinned: with several workers its code after an `await` may resume on
  another worker, as any task's. Code that needs the first thread runs in a task spawned there.
  The loop's own code runs on the first thread, outside any task, and a promise it leaves
  running (a timer it sets: the callback's promise) gets a task pinned to worker 0
  (sched_foreign.velt `start`), so the callback runs there too (#5203). What it spawns moves as
  any task (a stall rescue takes it off a worker 0 in a slow poll).

### A foreign loop hosting the executor

```ts
import { ForeignLoop, ForeignLoopWake, firstThread } from "velt/task";
import * as ffi from "velt/ffi";

declare c("tk") function tk_run(): i32;
declare c("tk") function tk_post_fn(): Ptr<void>;

@ffi.export("tk_on_wake")
function onWake(): i64 {
  return ForeignLoop.runReady();
}

export async function run(): Promise<i32> {
  // SAFETY: `tk_post_fn` returns `void tk_post(void *)`, which any thread may call.
  const wake = ForeignLoopWake.callback(unsafe { tk_post_fn() }, null);
  // SAFETY: runs the toolkit's loop, which calls `tk_on_wake` on this thread whenever it wakes.
  return await spawn(ForeignLoop.run(() => unsafe { tk_run() }, wake), { on: firstThread });
}
```

| | |
|---|---|
| `ForeignLoop.run(loop, wake): Promise<T>` | From a task on the first thread. Once worker 0 has nothing else to run, it calls `loop` instead of waiting, with no task's poll on the stack; resolves with what `loop` returned once it returned. |
| `ForeignLoop.runReady(): i64` | From the foreign loop, whenever it wakes: runs what is ready on the first thread (its tasks, due timers, ready sockets) until nothing is, and returns the ms until the executor next needs to run (-1: not until something wakes it). |
| `ForeignLoop.polls(): i64` | The task polls on the first thread so far, a count that only grows (worker 0's `E_POLLS`, one addition a poll): read before and after `runReady()`, whether that ran any task. |
| `ForeignLoop.steps(): i64` | `polls()` and what ran inside the polls: each microtask and reaction (worker 0's tickets, `E_TICKET`, which number them anyway), each turn of a timer or a yield, each woken promise. One poll may run several. |
| `ForeignLoop.fd(): i32` | A descriptor readable when the first thread has something to run (its sockets, another thread's wake); -1 where there is none. |
| `ForeignLoopWake.callback(fn, context)` | `void fn(void *context)`, which this std calls from a thread of its own: it must be safe on any thread and post something that makes the loop call `runReady()`. |
| `ForeignLoopWake.descriptor(fd)` | An 8-byte write of 1 to a descriptor the loop polls (an eventfd, or a pipe whose reader drains 8 bytes a wake). |
| `ForeignLoopWake.none()` | The loop polls `ForeignLoop.fd()` itself and wakes at the timeout `runReady()` returned. |

Rules:

- **`runReady()` runs only at the foreign loop's level.** Called while a `runReady()` of the same
  run is on the stack (a task's code called into the loop directly), outside any run before one
  ran, or off the first thread, it stops the program with a message saying which: each is a
  binding's mistake that would otherwise leave the loop asleep. A late wake, which a toolkit may
  deliver after its loop returned, runs nothing and returns -1. A modal loop entered from a task goes through
  `ForeignLoop.run` too.
- **Runs nest.** A run asked for from inside `runReady()` (a dialog's modal loop) is entered when
  the first thread next has nothing to run, inside the outer loop's step; its wake is the one used
  until it returns, and the outer loop's step goes on then. Runs asked for before any is entered
  are entered in the order they were asked for, each inside the one before.
- **The program waits for a run** as for a pending timer: `main` may return while a foreign loop
  runs, and the program ends once the loop returned and nothing else is left. A `main` that throws
  or returns an exit code other than 0 meanwhile ends the program at once, with its uncaught
  error, as Node ends one with work pending.
- **`process.exit`** while a foreign loop runs ends the process from the next `runReady()` (or at
  once from a task on the first thread).
- **Callbacks** from the toolkit on the first thread arrive inside the C call `loop` made, with no
  task's poll on the stack between `runReady()`s; they run at once, as for any C call made on an
  executor thread, so a callback can return a result to C. What one makes ready on the first
  thread (a task it spawns or wakes, its output) wakes the loop as it returns to C, so the loop
  calls `runReady()` only when woken, as toolkits do.
- **Module state.** The loop's own code runs outside any task, as `main`'s synchronous code does:
  its first access of module state takes the module lock (sched_module.velt), and it runs alone
  with respect to every task that uses module state until it calls into C or calls
  `runReady()`. Either one hands the lock over: Velt can't tell the C call the loop waits in
  (`poll`, a toolkit's iteration) from one that returns at once, so every call of a C function
  the program declares (or calls through a `CFunction`) on the lent first thread lets go of it,
  as Python's `ctypes` lets go of the GIL. The next access takes it again. A task on another
  worker then never waits for a loop that waits in C (#4942); the loop's writes before the call
  are seen in their order.
- **The callback wake** runs on a thread of std's while the first thread may wait for it (a run's
  end waits for wakes in flight before it frees the run): it must not wait for anything the first
  thread holds.

## Compilation

- **Sema** (crates/velt_sema/src/body/expr/spawn_options.rs `spawn_worker`): `on` must have
  the type velt/task's `FirstThread` and name it; it lowers to the worker index 0 that
  `{ worker }` passes to std/lang/hooks/sched.velt's `schedPinned`. On a
  C library's thread the pin stays with that thread, and its spawn, made for worker 0's block,
  takes it (std/lang/hooks/sched_foreign.velt `homeOf`, #4677).
- **Hosting** (std/lang/hooks/sched_foreign_loop.velt): `ForeignLoop.run` puts its job (a closure
  calling `loop` and handing its result to the waiting task through a `HandOff`) in a slot and
  asks worker 0 for a run. Worker 0's park (std/lang/hooks/sched_park.velt `hostWait`), finding a
  run asked for, calls the job in place of its reactor's wait. Inside a run, the park looks at the
  reactor without waiting; with nothing to run it notes the timeout, leaves its park word up and
  returns to the foreign loop. A wake that took the word down meanwhile (its eventfd write taken
  by the look; it may bring nothing the park looks at, as the end of a `main` another worker ran)
  ends the park instead, as after a wait, and the next one raises the word again: back in the loop
  with the word down, the next wake would write nothing and the loop would sleep through it
  (#4677).
- **`runReady()`** (std/lang/hooks/sched_foreign_loop_turn.velt) ends that park as a wait would
  (`resumed`) and takes worker 0's steps as `schedBlockOn` does, until the park goes back to the
  foreign loop: the turn the JavaScript host drives on WebAssembly (std/lang/hooks/sched_host.velt)
  in a native thread.
- **Wakes.** Another thread's wake of worker 0 writes its reactor's eventfd while the park word is
  up, as for any parked worker; that eventfd is in the epoll behind `ForeignLoop.fd()`. A loop
  with `none` sees it there. For `callback` and `descriptor`, the relay
  (std/lang/hooks/foreign_loop_linux.velt) is a thread that waits in `poll` on the epoll
  descriptor (which takes no event from it) and on worker 0's next deadline while worker 0 is in
  the foreign loop, then calls the wake, once per wait: worker 0 arms it with a generation each
  time it goes back to the loop, and the relay calls only for the generation it still finds armed.
  On macOS (std/lang/hooks/foreign_loop_darwin.velt) `fd()` is worker 0's kqueue, which another
  thread's wake (its `EVFILT_USER` trigger) makes readable too, and the relay waits in a kqueue of
  its own on an `EVFILT_READ` of worker 0's, enabled only while armed. A binding's callback there
  is typically `CFRunLoopSourceSignal` and `CFRunLoopWakeUp` on a source in the common modes, which
  also run during live resize and in modal panels.
  On Windows (std/lang/hooks/foreign_loop_win32.velt) worker 0's reactor is an I/O completion
  port, which can't be waited on with other handles, so `fd()` is -1 and a `none` wake is
  refused. The relay waits on the armed word while not armed (so worker 0 takes its own
  completions in `runReady()`) and, while armed, dequeues one completion from worker 0's port
  with the deadline as its timeout, posts it back as it was (key, overlapped structure, bytes: a
  socket's poll result stays in its request) and calls the wake. Armed again while it waits on
  the port, it is kicked by a completion of its own key, which it doesn't post back; worker 0,
  taking that one instead, reads it as a wake. A `descriptor` wake is an event's `HANDLE`, which
  the relay sets; a binding's callback typically posts a message to a window, which modal loops
  still dispatch, unlike a thread message.
- **The stall monitor** leaves worker 0 alone while it is out in the foreign loop, between
  `runReady()`s (sched_foreign_loop.velt `away`, read by sched_monitor.velt `stalled`): a wake
  takes its park word down before the loop gets to `runReady()`, which may take the loop's own
  work first. A rescue then took the events of worker 0's reactor, which the relay or the loop
  waits for, and moved the tasks they woke, and the loop was never woken for them (#4922). Back
  from the loop (a `runReady()`, or the run's end), worker 0 notes its progress before `away`
  turns false, so the loop's own work doesn't count as a stall. Inside a slow `runReady()` (a
  task's long poll, a loaded machine) worker 0 is rescued as any worker; the tasks of the
  timers the loop's code set are pinned there (`lent`, read by sched_foreign.velt `start`):
  moved, they fired off the first thread (#5203).
- **Ending a run**: worker 0 restores the outer run's wake, waits until no wake in flight reads
  the run's request, and frees it.
- **The module lock** (#4942): `runReady()` hands over the module lock that the loop's code
  holds outside a task (sched_module.velt `handOver`), as does the end of the run's job, and so
  does sched_foreign_loop.velt `beforeC`, which lowering calls before every call of a C function
  the program declares, or calls through a `CFunction`, in a program that notes the fact
  (velt_vir c_call.rs, c_thunk.rs). `beforeC` acts only while worker 0 is out in the loop
  (`AWAY`) and only on the code outside a task there: a task's poll keeps its lock. Since the
  lock may be gone after a call of `runReady()` or of `letGo` (`beforeC`'s hand-over; both never
  inlined), velt_opt's module_state.rs keeps no lookup of module state across one in a program
  with a foreign loop: after a call of one of them, of `schedBlockOn`, of a function that calls
  one (directly or not), or an indirect call, the next lookup asks again. A program without a
  foreign loop is optimized as before.
- **A handler's work** (sched_foreign_loop.velt `calledBack`, which lowering calls after an
  exported function's call in a program that notes the fact): as an exported function returns to
  C on the first thread between `runReady()`s, its output is handed off, and a task it queued
  there takes worker 0's park word down (`unpark`), whose eventfd write wakes the loop as another
  thread's wake does.
- **`main`'s outcome** (crates/velt_vir/src/lower/entry_foreign.rs): in a program that notes the
  fact, `velt_main` hands std, before `schedBlockOn`, the root's state and two compiled functions:
  whether the root failed (`MainFailed`, which reads its result and does nothing else) and the
  code after it (`MainFinish`, as a JavaScript host gets it). When the root leaves while worker 0
  is lent and it failed, std runs `MainFinish` (the uncaught error) and exits with its code; when
  it returned 0, the code after it runs once the loop returns, as without a loop.

## Runtime cost

Every path is behind `stdUsed("foreignLoop")`, which only the foreign loop's native modules note
(`prepare`, reached from `ForeignLoop.run`): a program that doesn't call it compiles to the same
VIR as without this design (`bench/vir_identical.sh`), WebAssembly's prebuilt executor leaves the
paths out, and `on: firstThread` is the existing pin. A program that hosts the executor pays a
thread (the relay, for `callback` and `descriptor` wakes), a `poll` and a write per wait of the
foreign loop, and one thread hop for a wake from another thread. A C call the program makes pays a
relaxed load (whether worker 0 is out in the loop), and on the loop's thread a call (`letGo`), a
thread-local read and, with the module lock held, its release. The first access of module state
after such a call, or after `runReady()`, looks its block up again instead of using the one the
function looked up before (about 19 instructions in a release build on x86-64): the module lock
may have gone in the call.

## Diagnostics

- ``` `on` takes `firstThread`, found `i64` ```, with the note
  `import { firstThread } from "velt/task"`; `` `on` takes `firstThread` itself `` for another
  expression of its type (a call: its value is dropped, so nothing in it would run).
- `the task's place is given twice` when `on` and `worker` are both given.
- Misuses stop the program with a message, as `spawn` with a worker out of range does:
  - `ForeignLoop.run: not on the first thread: call it from a task spawned { on: firstThread }`;
  - `ForeignLoop.run: this OS has no foreign loops yet`;
  - `ForeignLoop.run: the OS refused the descriptor or the thread that watches the executor`;
  - `ForeignLoop.runReady: not on the first thread`;
  - `ForeignLoop.runReady: no ForeignLoop.run has run a loop yet`;
  - `ForeignLoop.runReady: a task's code entered this loop itself: enter it with
    ForeignLoop.run`.

## Alternatives considered

- **A main-loop concept in std** (an application object, a `MainLoop` with per-toolkit wakes):
  toolkit-specific, and every toolkit differs in what it owns. The two primitives serve a GUI
  toolkit, a game loop and an embedding host alike; the rest belongs in their packages.
- **`runReady()` from inside a task's poll** (the task calls the toolkit's loop itself): each call
  would be a turn nested in that task's poll, which could poll the same task again; the executor's
  per-poll state is not reentrant. Handing the thread over from the park keeps every step at the
  executor's level, where libuv's embedders call `uv_run`.
- **The wake as a Velt closure**: it is called from the relay's thread, concurrently with the
  first thread, which the transfer rules can't check for a plain parameter; a C function and its
  context, or a descriptor, are data.
- **A wake call in `unpark`** (no relay hop): faster by a thread hop, but it adds a branch to every
  wake of every program; the eventfd that `unpark` writes already reaches the relay.

## Limitations

- On Linux, macOS and Windows (on Windows without `fd()`, so without a `none` wake).
- `ForeignLoopWake.callback` takes a raw function pointer (`Ptr<void>`), so only packages allowed
  native code (`allowNative`) build one; `CFunction` will type it.
- A blocking call on the first thread blocks the foreign loop too: blocking C calls belong in
  `declare c async` or on another worker.
