# Runtime C ABI, part 2: async, std/fs, std/net, process, shared state, strings & JSON

Implemented by std on every target (no runtime of Rust code is left since #2196 M5), tested by
std's tests and the goldens. It changes only through a reviewed contract change.
Everything from [rt_abi.md](rt_abi.md) holds (`bool` is `u8`, `VeltStr` = static / inline /
counted heap string, see rt_abi.md "Strings"). All functions are `#[no_mangle]`, `extern "C"` or
`extern "C-unwind"` (§1.5); VIR signatures are scalar/pointer only. No row of this file names a
function of the deleted runtime, and each row of the executor's says no runtime defines it
(`crates/velt_common/tests/documented_abi.rs` checks it).

Semantics follow https://veltlang.com/docs/reference/async/: a stored promise **starts when it
is created** (`schedStart`, §1.1) and runs as a local promise of the task that created it;
directly awaited calls are embedded state machines.

**Which executor runs the tasks.** On a native target the executor is written in Velt
(std/lang/hooks/sched*.velt): lowering calls its hooks in place of the task and promise
functions of §1 and §2 (velt_vir `lower/sched.rs`; the externs std declares are listed in
velt_common `std_hooks::SCHED_EXTERNS`), and the hooks keep the semantics this file states. No
runtime has a future of its own: files, sockets and timers are std's (§5, §6, §14). Native
targets have no runtime: a promise shared outside any task (a C
library's thread, the program's thread before the executor started) and every share in a program
without the executor go to std's off-task hub (std/lang/hooks/share_off.velt, #3782, #2196 J).
Both WebAssembly targets run on the executor in Velt, on their one thread, as a native program
does (#3905): `wasm32-wasip1` from `velt_main` to its end, `wasm32-unknown-unknown` (a JS host) in
the turns the host drives (§2.5). No runtime has an executor or an async function there: std's
WebAssembly variants run file operations as blocking-pool jobs over its sync calls
(std/fs/rt_wasi.velt), answer sockets without the runtime (std/net/rt_none.velt) and await no
runtime leaf.

## 1. Awaitable protocol

```c
typedef uint32_t (*PollFn)(void* state, void* cx);   // 0 = PENDING, 1 = READY
typedef void     (*DropFn)(void* state);

typedef struct VeltFut {                             // every runtime-owned future (16 bytes)
    uint32_t (*poll)(struct VeltFut* self, void* cx);
    void     (*drop)(struct VeltFut* self);
} VeltFut;                                           // result slot at byte offset 16

typedef struct VeltWakerHeader VeltWakerHeader;     // a block starting with its table
typedef struct VeltWakerVt {                         // a waker's C functions
    const VeltWakerHeader* (*clone)(const VeltWakerHeader* w); // one more reference
    void (*wake)(const VeltWakerHeader* w);          // wakes, gives a reference back
    void (*wake_by_ref)(const VeltWakerHeader* w);   // wakes, keeps the reference
    void (*drop)(const VeltWakerHeader* w);          // gives a reference back
} VeltWakerVt;
struct VeltWakerHeader { const VeltWakerVt* vt; /* the waker's own fields follow */ };

typedef struct VeltCx {                              // what `cx` points to (2 pointers)
    const uint32_t*        await_word;               // offset 0: read by generated code
    const VeltWakerHeader* waker;                    // the task's waker, borrowed for the poll
} VeltCx;
```

**Compiled `async function`** (emitted by lowering):
- A state struct, align ≤ 16, whose **result `T` is at offset 0** (the first field). The rest
  (resume tag, live locals, embedded child states, heap-future pointers) is the compiler's business.
- `uint32_t <f>$poll(void* state, void* cx)`: runs until the next suspension; returns 0 after the
  awaited child returned 0 (the child registered `cx`'s waker), or 1 after writing the result.
  Must not be called again after returning 1.
- `void <f>$drop(void* state)`: drops the live locals of the current suspension point
  (including pending children / heap futures). **Never drops the result slot.** The runtime calls it
  exactly once iff a future is dropped before completing (cancellation); after READY nobody calls it
  — the awaiter moves the result out.
- Before the first poll a state may be moved/copied bytewise (the runtime copies initial states
  into tasks); it must not contain pointers into itself until it has been polled. After the first
  poll it never moves.
- `cx` points to a `VeltCx`: the task's **await word**, then its **waker**, one pointer to a
  header whose first word is its table (tokio lays out its task headers the same way). A
  task header starts with it; a C library's waker is any block that starts with its own table.
  Generated code passes `cx` on and reads only the word (below, "Awaiting"). The waker contract,
  for every table:
  - The waker in `cx` is borrowed for the poll call: a callee may `clone` it and `wake_by_ref`
    it, never `wake` or `drop` it. A reference from `clone` ends in exactly one `wake` or `drop`.
  - All four functions may be called from any thread, including threads Velt did not start
    (tokio's, a GPU driver's callback): on the borrowed waker during the poll, on a reference
    from `clone` at any time.
  - The reference count is atomic.
  - A wake after the task finished is harmless: the count keeps the header alive until the last
    reference is given back.
- Generators (`function*`) reuse this state-machine shape without the runtime: their poll
  function is called with a null `cx` and returns 0 (done), 1 (a value is in the result slot)
  or 2 (the slot holds the `Err`), and `$drop` closes a suspended generator (it runs `finally`
  blocks). Async generators (`async function*`) are polled with the awaiting function's `cx`
  and return 0 (pending: the waker is registered, as for any poll), 1 (done), 2 (a value) or 3
  (an `Err`); setting tag bit `0x4000_0000` (`$close`) and polling to completion closes one,
  awaiting its `finally` blocks. Nothing of this crosses the runtime ABI either (velt_vir
  `async_fn/generator.rs`): the runtime never sees an async generator, only the futures of
  the functions that drive it.

**Awaiting** (inside a poll function):
- *Compiled child, fast path (no allocation):* the child state is a field of the parent state.
  Initialize it, then `r = child$poll(&st->child, cx); if (r == 0) return 0;` and read the result
  at `&st->child + 0`.
- *Heap future `f` (leaf, join handle, boxed promise):* `if (f->poll(f, cx) == 0) return 0;`
  then move the result out of `(char*)f + 16` (type given per function below), then
  `f->drop(f)` (cancels it if still running and frees it; never touches the result). Compiled
  code calls through the header itself, with the C calling convention (unwinding allowed); the
  runtime has no function for either. On wasm32 each header entry is an 8-byte slot holding the
  function's table index in its low 4 bytes, as every pointer slot there.
- *The step after an `await`* (user code; std code takes none, its prelude counts Node's steps
  with `velt_sched_microtask`): once the child or heap future is READY, the code after the `await`
  runs one microtask later, as in Node. `if (*cx->await_word != 0) { t = schedAwaitTick(cx); if
  (t != 0) { st->ticket = t; suspend; on resume: if (!schedAwaitReady(st->ticket, cx))
  return 0; } }`. An inline `await Promise.all([…])` takes two such steps once it settles (Node
  settles the joined promise in the reaction it queues on the deciding input, and the `await`'s
  step follows). The first is `schedAllTick(cx, place, true)` where an element is not a call of an async
  function: `place` (`schedAllTick(cx, place, false)` after a pass that finds an input settled and
  others pending) is the ticket of the reaction Node queues then for that input, which no entry of
  the queue has; where it is still to come, the awaiter's waker is queued there. A started
  promise polled before the entry its settling queued for the awaiter is PENDING until then. An input
  that rejects in the awaiter's own poll waits while another, PENDING this way, has rejected
  (`schedAllBehind(i, j, wraps)`): that one's reaction comes first. The result stays where it is (child state offset 0, or moved out of the heap
  future before it was freed) and is dropped by the cancel path of that suspension. The word is
  0 while no other job of the task could run first (its microtask queue is empty and no
  synchronous run is under way: a started promise's first run, a promise run from inside another
  poll, the evaluation of an inline `Promise.all`'s elements when one is a call of the program's
  async function, which raises the word itself and lowers it on every way out: velt_vir
  async_fn/all.rs), so `await`-only code pays one load and branch. A program that calls none of
  `schedStart`, `velt_sched_microtask`, `velt_sched_latch_open`, `schedDetach`,
  `schedRace` (both kinds), `schedAll` and has no inline `Promise.all` in
  its own (not std's) code can never make the word non-0;
  lowering drops its checks (velt_vir `async_fn/await_order.rs`): from the pass on that follows one
  in which nothing did, checked again by the last pass. One whose only way is an inline
  `Promise.all` keeps them, except in the entry's poll when only `velt_main` refers to it: a
  join's raise ends inside the poll that made it (it raises the word from a child's first poll on
  and lowers it before an element that awaits), and the root's poll never runs inside another
  poll of its task. One with an `await` in an element after the first counts as an observer for
  the entry too: that `await`, the entry's own, takes its step behind those of the children
  started before it, which its resume polls first.
- Every runtime function returning `VeltFut*` allocates exactly that object and does no work until
  the first poll, except that a timer's deadline is fixed at creation (like Rust's `sleep`).

| Symbol | Signature | Notes |
|---|---|---|
| `schedShare` | `(VeltFut* f, u64 result_size, void (*share)(const void* src, void* dst), void (*result_drop)(void* slot)) -> VeltFut*` | No runtime's [std's `schedShare` on every target, or `shareOff` in a program without the executor]. Another holder of promise `f` (§1.2): a new handle on `f`, which is now shared; null stays null. `share` writes another reference to a result into a slot (null: the bytes are copied), `result_drop` drops one (null: nothing to drop) |
| `schedFutId` | `(VeltFut* f) -> u64` | No runtime's [std's `schedFutId` on every target, or `shareOffId` in a program without the executor]. The identity of promise `f` (§1.3): what `===` and `Set` / `Map` keys compare and hash for a promise; the same for every holder of a shared promise; null gives 0 |
| `schedPeek` | `(VeltFut* f) -> u8` | No runtime's [std's `schedPeek`, std/lang/hooks/sched_peek.velt, on every target, and `0` with no call in a program without the executor, where nothing is awaited]. What `console.log` shows of a promise its owner holds: `1` when its result is in the slot (+16; a `Result` tag first for a promise that can reject), `0` while pending. Polls, claims and moves nothing. A future that only runs when awaited (a runtime leaf, a join handle, a combinator, a promise created outside a task) reads as pending |

Bounded drop nesting (#543) is std's (std/lang/hooks/drop_queue.velt, #2196): a drop that can nest (glue whose type leads back to itself) counts itself in this thread's state word, std's `STATE` (`ThreadLocal<u32>`), which compiled code reads and writes inline as a `velt_tls_*` value (rt_abi.md "Thread-local values"; velt_vir `tls::DROP_STATE_SLOT`): bits 0..29 count the drops under way, bit 30 says something was queued, bit 31 that the queue is being drained. Per drop: `n = STATE; if (n & 0x3fffffff) >= 128 { dropQueue(value, drop) } else { STATE = n + 1; <drop>; m = STATE - 1; STATE = m; if m == 1 << 30 { dropDrain() } }`. `dropQueue` keeps `value` and its drop glue (a closure env's drop, a field or struct value moved to a heap box, or a box with its last reference) for the end of the outermost drop and sets the queued bit; `dropDrain` drops the queued values, which may queue more, in the order they were queued, then gives the queue's block back and clears the word. A caught panic (std/task/unwind.velt) restores the word and drops what is still queued (`dropRecover`).

`Promise.all([a(), b()])` with a static list should be compiled inline instead (children embedded,
each polled until done, done-flags in the state): no allocation.

### 1.1 Started promises (hybrid promises)

`const p = f()` compiles to `p = f(args)` (the boxed constructor, `schedBox`) followed by
`schedStart(p, result_drop)`. Direct `await f()` and `spawn(f())` never box or start.
- Starting runs the state's poll right away (so `f` runs until its first suspension, like JS)
  and adds `p` to the **local set** of the task being polled. Every task root (`block_on`,
  `schedSpawn`, HTTP handler requests) first polls its woken local promises, then its own
  state; local promises of a task are never polled concurrently with each other or with the
  task (they may move between workers with it). A local promise's poll gets a waker that queues
  it in its set and wakes the task. When one finishes, its awaiter runs at once if it is the
  task's root or another promise of the set (a JS microtask), else it is woken.
- Polling a started promise (`f->poll`): READY once it finished (the awaiter then owns the
  result at +16). Polled from inside the task that drives it while it is not woken, the awaiter
  polls its state directly with its own `cx` ("adopts" it: its leaves then wake the awaiter, with
  no trip through the set — e.g. `Promise.all` over stored promises); otherwise the awaiter's
  waker is registered and the set drives it. Any task may await it. An adopted promise that is
  dropped, or awaited from elsewhere, goes back to its set.
- Dropping an unfinished started promise (`f->drop`) does **not** cancel it: it keeps running
  and `result_drop` disposes of its result when it finishes (`quiet_drop` instead once
  `schedHandled` marked it). Dropped after finishing without being
  awaited, the result is dropped then. The node is freed when the owner, the set and every cloned
  waker let go of it (reference count).
- If a task's root finishes while local promises are unfinished, they move to an orphan task that
  drives them to completion and holds a keep-alive reference (the program entry waits, §7) while
  any of them is not a timer's (`velt_sched_timer_turn`). A
  cancelled task (dropped before finishing, e.g. an HTTP request whose client disconnected)
  cancels its unfinished local promises (their `DropFn` runs); awaiting one of those afterwards
  is a fatal error.
- Outside a task (no `block_on` running), `schedStart` does nothing: the promise runs
  when it is awaited or spawned. A synchronous `main` of a program that calls `schedStart`
  or `schedSpawn` anywhere runs inside `schedBlockOn` (a root that calls `main` and
  stores its result at `state+0`), so this happens only in module initializers.
- Layout: a boxed future is `[head (96 bytes)][VeltFut hdr][state]`; the head holds the state's
  poll/drop, `result_drop`, the reference count, flags, the set and the awaiter's waker. Code
  pointers live only there and in the `VeltFut` header (hot-reload rule, §13.5).

### 1.2 Shared promises

A promise is a shared value (https://veltlang.com/docs/reference/async/ "Promises"): where sema
shares a promise place (`Intrinsic::Share`, or a clone of a value holding a promise), lowering calls
`schedShare(f, ...)` and gives the new holder the future it returns. A program that never
shares a promise never calls it, and its futures are unchanged. Natively the hubs are std's, and
they keep these rules: the executor's (`schedShare`, std/lang/hooks/sched_share.velt) for a share
on a task, and the off-task hub (`shareOff`, std/lang/hooks/share_off.velt, #2196 J) for a share
where no task is current (a C library's thread, the program's thread before the executor started)
and for every share in a program without the executor. The off-task hub is behind a lock, so its
holders may be awaited and dropped on any thread and task; its original is driven by the first
waiter, as below, and a holder of it shared on a task is another holder of the same hub.
- The first share moves the original future's header entries to a side record (the hub, found by
  the future's address) and replaces them with the runtime's own. The original pointer stays its
  first holder's. Every share returns a new handle: a small heap future with a result slot at
  +16, with the hub in front of its header. Each holder is awaited and dropped as one future.
- Awaiting is unchanged for generated code: poll until `READY`, move the result out of +16, drop.
  Before a holder returns `READY`, it writes a fresh share of the settled result into its slot,
  using the `share` glue. That gives the same object for an object result, and a copy of a
  string or a value.
- A started original future is driven by its task's set: the hub awaits it with a waker of its
  own, and when it finishes every waiting holder is queued in the task's microtask queue (as
  `velt_sched_latch_open` queues its waiters) in the order they started waiting, as Node queues a
  promise's reactions. `schedRace` over a holder that settled takes it before a child that
  only finishes when the race polls it. Any other original is driven by the first holder that
  waits, with its own `cx`; when it settles there, that holder goes on as the awaiter of an
  unshared promise would, and the others are queued the same way.
- Dropping a holder never cancels the promise. The last holder drops the settled result with
  `result_drop`. If the promise has not settled, the last holder restores the original header
  and drops the future, which then behaves like any dropped promise: a started promise runs to
  completion, and its own result drop reports an unhandled rejection. A waiting holder that is
  dropped wakes the others, so the first of them drives the promise.
- The runtime functions that recognize boxed promises by their header (`schedStart`,
  `schedHandled`) treat a holder as some other future. A peek (`console.log`) reads the
  settled result.
- `schedTransfer` of a holder (the holder goes to another task: `spawn`, a channel, a
  closure capturing it) hands it over: a new holder awaits the promise on this task inside a
  started promise of its own (the proxy), whose result `transfer` moves or copies for the other
  task as for any promise handed over (#160); a null `transfer` (a result with nothing counted)
  copies it as it is. The holder handed over forwards its polls and its drop to the proxy, so
  the other task gets a copy made on the promise's task. On the other task the holder is a
  promise of that task: `schedShare` of it shares its proxy there, and handing it on
  again hands over its role in that promise the same way.
- Every holder has the same `poll` and `drop` entries, which say only that a future is shared.
  An original future is found in the runtime's table of hubs by its address, and a handle never
  is.
- A shared promise stays on the logical task where it was shared (its task id: the
  orphan task driving a task's promises after its root returned has the same one; on
  WebAssembly, the task a started promise runs for). A holder that is polled, shared, peeked or
  dropped on another task without having been handed over (above) stops the program with a
  fatal error (exit code 101), unless the thread holds the module lock (§ module state; on
  WebAssembly: the program has module state). That is all the check tests. It is sound because
  the task the promise is shared on holds the lock whenever it runs too: a holder reaches
  module state only through code holding the lock, so the task it is shared on put it there
  or first used it from there, and is a *touched* task from then on, whose every poll takes
  the lock. So
  the tasks using a holder read from module state (a `Map` of promises in flight), its
  result, and the objects reached from that run one at a time.
- On native targets a promise shared on a C library's own thread (in an exported function it
  calls) stops the program with a panic naming #3782, whatever the executor's workers run
  meanwhile and before the executor started too, until such a share can be handed to the
  executor in Velt (std/lang/hooks/sched_share.velt `offWorker`). The off-task hub
  (std/lang/hooks/share_off.velt) serves only a program that runs nothing on the executor: its
  promises are runtime futures, driven by
  their first waiter.
- A started original's result is claimed (`OWNER_DELIVERED`) only under the hub's lock, by the
  hub's waker on the promise's task or by the holder that saw it finish, whichever comes first;
  the other finds it settled.

### 1.3 Promise identity

JS compares promises by reference (#1682). Each holder of a shared promise is a pointer of its
own, so lowering compares and hashes promises with `schedFutId` (natively std's hook
`schedFutId`, std/lang/hooks/sched_share.velt, which follows a holder of the off-task hub to its
original, or `shareOffId` in a program without the executor, std/lang/hooks/share_off.velt): the
original future of a shared promise (it stays allocated while any
holder lives), the future itself for an unshared one (the same pointer once it is shared, so a
hash taken before stays valid). A shared promise that isn't a node of the executor in Velt (a
join handle, a `sleep` kept as a value, a runtime leaf) keeps its own address too: it becomes
the holder of a node that drives it, whose hub keeps it allocated while any holder lives
(std/lang/hooks/sched_share_leaf.velt).
- A converted promise is a new future: a `Promise<T, E1>` as a `Promise<T, E2>`
  (`Intrinsic::PromiseWiden`, a wrapper owning `inner`), or a `Promise<T>` as a
  `Promise<unknown>` (`Intrinsic::PromiseSame`: a `then` converting the value, which awaits a
  holder of the promise). Lowering marks it with `schedFutAlias` before it runs: when the
  promise it converts is shared, it keeps a holder of that promise of its own until its owner
  drops it, and its identity is that promise's.
- Its rejection is that promise's, reported once. A `then` converting a value awaits the
  promise through a view (`schedFutViews` around its creation), whose taking the result
  handles nothing; when the converted promise's rejection is unclaimed at the microtask
  checkpoint, it is reported only if no other holder of the promise took the result, and
  dropped with `quiet_drop` otherwise. Taking a converted promise's result (its owner, a
  holder of it, a combinator) counts as taking the promise's, so every other conversion of it
  is quiet too.
- A wrapper kept as a value whose `inner` is a started node that can reject takes `schedConverts`
  instead: `inner` stays watched as any stored promise is, so its rejection is reported at the
  checkpoint unless someone read the wrapper, which reads `inner`, or handled it, which handles
  `inner`. std finds `inner` from the end of the wrapper's state (its last two words are `inner`
  and the byte that says whether it was polled).
- Identity stays on the task: a converted promise handed to another task
  (`schedTransfer`) or given up (`schedDetach`) gives up its holder and record
  there, on its own task, and a lazy marked node is never started by `schedStart`. A
  holder handed over is its proxy's promise on the other task.
- WebAssembly keeps identities but has no views: a
  converted promise's rejection is reported as its own there.

### 1.4 Host promises (JS hosts)

The call of an async host function (`declare host("m") async function f(…): Promise<T>`,
https://veltlang.com/docs/reference/host-functions/) is the import `m.f`, which calls the JS
function and returns a `u32` id under which the glue keeps its JS promise, then a promise leaf over
that id (`schedHostPromise`, below), and the promise of a std hook awaiting the leaf (velt_vir
`lower/host.rs`). The leaf's result is a promise's: a `Result`, its tag (0, a value)
at +0 and at +8 std's `HostSettled<W>` (std/host/promise.velt) in its foreign
layout, `{ VeltStr code; VeltStr message; W value; }` (offsets 0, 24, 48): `W` is `T`, `u32` (a
`HostRef` slot, 0 for `null`) for `HostRef` and `HostRef | null`, and `bool` (unused) for `void`.
The hook throws `IoError(code, message)` when `code` is not empty, else makes the `T` of `value`;
the call's promise is a `Promise<T, IoError>`, started like a compiled async function's call (§1.1).

`VeltFut* schedHostPromise(u32 id)` (a JS host; std's `schedHostPromise`, a leaf of the
executor in Velt, std/lang/hooks/sched_host.velt): the leaf of host promise `id`; result
`HostSettled<W>`. Pending until the host settles the promise (`velt_settle`, §2.5); polled then,
it calls the host function `velt:turns.take(id, slot)`, which writes the outcome to the zeroed
slot (the value as the import's result convention writes a result of its type, or the
rejection's name and message as strings) and forgets the promise. Dropped before that, it calls
`velt:turns.forget(id)`. A pending one holds a keep-alive reference.

### 1.5 Promises that catch panics (`catchPanic`)

A panic (std's `panicExit`, rt_abi.md "Control") ends the process unless the thread is polling a started promise that
catches panics. Then it prints the message as usual and unwinds (a Rust unwind with a private
payload) through the compiled frames to the runtime's poll of the nearest such promise. Compiled
functions therefore have unwind tables and are not `nounwind` (LLVM; Cranelift always emits unwind
tables). In a program that doesn't catch Velt panics (`catchUnwind`) they contain no landing pads:
nothing in an unwound frame is dropped. In one that does, a call in a frame that owns values has a
cleanup pad (vir.rs invariant 14; docs/internals/design/unwinding.md "Cleanup in unwound frames"),
and the frame's personality lands there only for Velt's own exception: this Rust unwind is a foreign
class to it and passes those frames in both phases, so their pads don't run and what the frames own
leaks. Every runtime function an unwind can pass through is `extern "C-unwind"`: the task ABI (§1, §2: `PollFn`, `DropFn` and the functions that poll promises) and the futures
behind it. The others stay `extern "C"`; a callback they run (drop, transfer, trace glue) runs no
user code.

A promise catches when `catchPanic` marked it (below) or when it was started, or is polled, while a
catching poll runs up the stack. A panic stopped at its poll marks it panicked: it counts as
finished, its result slot is never read, transferred or dropped, its state is leaked, and the node
is never freed. Its owner's await raises the panic again (unwinding further or ending the process),
so a panic travels through `await`s as through calls. Every path that reads a finished node's result
slot checks for it: a shared promise's holders raise it (§1.2; a holder that drives a lazy original
catches it for all of them), combinators that poll it raise it, and its result is never dropped,
transferred or handed to `mark_handled`'s quiet drop. A catching poll also records the thread's
runtime-level holds (the `Mutex` count and how the module lock is held, §9) and puts them back when
it catches, releasing a module lock taken for a `with`; the program's own `Mutex` stays locked.
WebAssembly does not unwind: there a panic always ends the program, and its catch
(std/task/catch_rt.velt) says no promise took the arming. No runtime function is involved (#2196).

std's `catchPanic(body)` (std/task/panic.velt, through `#task-catch`: std/task/catch_sched.velt on
the executor in Velt, std/task/catch_rt.velt on WebAssembly) arms, calls `body` and stores its
promise (which starts it and takes the arming before its first poll; the first promise started
after arming takes it), takes the handle, awaits `settled`, and throws `PanicError(message)` or
awaits the promise. Arming and taking happen in one poll with no `await` between them. On
WebAssembly `take` gives no handle, and `catchPanic` awaits the promise.

## 2. Tasks

A native program runs on the executor in Velt (std/lang/hooks/sched*.velt): lowering calls its
hooks (`sched_block_on`, `sched_spawn`, `sched_spawn_fut`, `sched_yield`, `sched_finish`) in place
of the runtime's task functions, which are gone (#2196), and so does a WebAssembly program
(#3905). Each row below says what serves its symbol.

| Symbol | Signature | Notes |
|---|---|---|
| `schedTlaAt` | `(const VeltStr* site)` | No runtime defines it: lowering calls the executor in Velt's `schedTlaAt` (std/lang/hooks/sched.velt) on every target. A top-level `await` (std/lang/hooks/process.velt `topLevelAwaitAt`) at `site` (`path:line:col`, a string literal) suspends: called on the suspending path only (an `await` that goes on at once calls nothing), two atomic stores of the literal's bytes, no lock, no allocation. When the root can never finish, the site stored last makes the program write `Warning: Detected unsettled top-level await at <path>:<line>` and exit with 13, as Node does; with none stored it exits with 0 (std/lang/hooks/sched_end.velt) |
| `velt_sched_keep_alive_acquire` | `()` | No runtime defines it: lowering calls the executor in Velt's hook on every target (std/lang/hooks/sched_end.velt `keepAcquire`). Takes a keep-alive reference: a ref'd timer is pending (std/prelude/timers.velt). |
| `velt_sched_keep_alive_release` | `()` | No runtime defines it, as `velt_sched_keep_alive_acquire` (`keepRelease`). Releases one reference taken with `velt_sched_keep_alive_acquire`; the caller keeps them balanced. |
| `velt_sched_timer_unref_due` | `() -> VeltFut*` (result `bool`) | No runtime defines it: lowering calls the executor in Velt's hook on every target (std/lang/hooks/sched_end.velt `unrefDue`): a due `unref()`'d timer asks whether to drop its callback, true once the process was seen with nothing left that can happen, as Node exits without running it (std/prelude/timers.velt). |

No runtime starts threads or runs tasks: the executor in Velt polls every future, and velt
dev's listener handover is std's (§13.1).
Neither the compiler nor the runtime reads `VELT_SCHEDULER`.
Programs run on the executor in Velt (std/lang/hooks/sched*.velt), with `VELT_THREADS` workers
(a positive integer) or one per core. With more than one worker it rescues a stalled one
(std/lang/hooks/sched_monitor.velt); with one, only when `VELT_RESCUE=1`: no monitor thread, and a
poll that runs on holds back the rest, as in Node. `VELT_RESCUE=0` turns the rescue off, for
counting instructions with `VELT_THREADS=1` (`bench/nightly.sh`). `VELT_RESCUE_STATS=1`
makes the program print the rescues, spares started and lock hand-overs to stderr at its end
(std/lang/hooks/sched_stats.velt).
Panics inside tasks print `panic: <msg>` and exit 101 (same hook as sync code).

### 2.1 Latches (`new Promise`)

A one-shot latch (`u64` handle, §3.2): the waking half of `new Promise`
(std/lang/promise/settle.velt keeps the settled value in Velt code). Thread-safe; no callbacks are
stored (§13.5).

| Symbol | Signature | Notes |
|---|---|---|
| `velt_sched_latch_new` | `() -> u64` | No runtime's [std's, std/lang/hooks/sched_latch.velt]. A closed latch |
| `velt_sched_latch_free` | `(u64 latch)` | No runtime's, as `velt_sched_latch_new`. Releases the handle (a pending wait keeps the latch alive) |
| `velt_sched_latch_open` | `(u64 latch)` | No runtime's, as `velt_sched_latch_new`. Opens it and resumes every waiter; a no-op when open |
| `velt_sched_latch_wait` | `(u64 latch) -> VeltFut*` | No runtime's, as `velt_sched_latch_new`. Completes (unit result) once the latch is open |

### 2.2 Channels (`velt/sync`)

`Channel<T>` (std/sync/channel.velt) is std code with no runtime functions. A channel is a
handle struct around a `shared` core whose block is raw memory from `velt_heap_alloc` (the
std-only intrinsics `rawAlloc`/`rawFree`): the items in a ring, moved in and out with
`slotStore`/`slotTake` under a spin lock (a sent value is transferred like a `spawn` argument by
`slotTransfer` before the lock is taken, so a deep copy never runs under it), and the tasks
waiting in two intrusive lines (receives, sends). A wait is a heap future
(§1) std makes (`fnAddress` for its poll and drop): it holds a clone of its poll's waker (§1's
C waker, on every executor), joins and leaves its line in constant time, and is woken after the
lock is let go. Values still queued when the last copy of a channel is dropped are dropped with
it. Process-wide objects std needs (velt/net's websocket topics, the `fetch` client's HTTP/2
sessions) are kept in static atomics (`Atomic<shared<T> | null>` module constants), released at
exit for the leak counters.

### 2.3 Abort signals (`velt/task`)

Each signal's `u64` handle is owned by a private `shared` cell in std/task/signal.velt and released
once, at the cell's last reference; no handle is public. Aborting sets a flag, stores the reason and
wakes the waiters; it never cancels anything itself. No code pointers are stored.
`AbortSignal.timeout`'s timer is std's, one of Node's timers (`velt_sched_timer_*`,
std/task/signal_timeout.velt): its promise holds a reference to the signal until the delay is up and
aborts it with a message carrying the delay, and std passes `timed` to a wait for it. A signal made
by `any` holds references to its sources until it is aborted (they reach it only through links it
owns).

The signals are std's on every target (std/task/signal_sched.velt over signal_core.velt, in raw
memory; a wait is a heap future linked into its signal, woken in the order the waits began); no
runtime has functions for them.

### 2.4 Task groups (`taskScope`)

The live-children count of a `taskScope` is std code on every target (std/task/group.velt: an
atomic word and a channel the last child closes); the runtime has no functions for it.

### 2.5 Turns a JS host drives (wasm32-unknown-unknown)

A JS host's thread belongs to its event loop, so nothing waits on it, and nothing unwinds through
the module: every call from the host returns normally, with the executor's state on the heap.
The turns are the executor in Velt's (std/lang/hooks/sched_host.velt, #3905): on
`wasm32-unknown-unknown`, `velt_main` hands `main`'s root task to them instead of blocking on it,
and returns. On both wasm targets `cx` is the executor in Velt's `VeltCx`, its words 8 bytes wide
(the waker at offset 8); a function whose address crosses takes machine words (#3905's P).

- `schedHostMain(PollFn poll, const void* state, u64 size, u64 align, int32_t (*finish)(void*
  state))` (std's `schedHostMain`): moves the root's unpolled state (`size` bytes, aligned to 16)
  to the heap, tells the glue the program is hosted (`velt:turns.hosted()`) and runs the first
  turn. `finish` is the code `velt_main` runs after the root on other targets (the uncaught
  error, the exit code), which the turns call with the heap state once the root is done; then
  they free the state.
- `void velt_turn(void)` (export, std's): a turn: the worker's steps, as worker 0's loop takes
  them (`schedBlockOn`, `schedFinish`), until it would wait in its reactor; then ask for a
  wake-up at the earliest timer (`velt:turns.set_timer(ms)`, -1: none; every turn asks again: a
  host may call early, as hosts round delays). The end follows native programs: once the root is
  done, `finish` runs at once (an uncaught error is reported then, whatever is still pending). A
  code other than 0 ends the program; with 0 the turns go on until no task is live. When nothing
  can wake a task any more (no timer, no keep-alive reference, no unsettled host promise), the
  program ends too (sched_end.velt; exit code 13 when the root waits at a top-level `await`
  nothing can settle). Then `velt:turns.done(code)`. No-op once the program ended.
  A task that is always ready (a loop on `yieldNow()`) would keep the turn from ever returning, and
  no host promise settles during a turn: while one is pending, a turn asks for the next at once after 4 ms,
  after 4,096 steps in which the host's clock did not go on (some stop it while a program runs), and
  after 1,000,000 steps whatever it says (`velt:turns.again()`) and returns, if a task is ready. Timers
  fire within a turn, so a program that waits for no host promise has none of this. Nor has one whose
  host sets its timers itself (`velt:turns.gives_way()`, asked once, is false): a server keeps a
  request open for each turn asked for, and draws nothing.
- `void velt_settle(u32 id)` (export, std's): host promise `id` settled: wake the task its leaf
  registered (none if the leaf is gone), then a turn.
- `velt_start` (export) is `velt_main`: it returns the exit code, which the glue takes as the end
  only for a program that is not hosted.

The turns call the host functions of the glue (crates/veltc/js/velt_web.mjs) of
`velt:turns`: `hosted()`, `set_timer(f64 ms)` (call `velt_turn` in `ms` milliseconds, replacing
the previous request; a negative `ms` cancels it), `again()` (call `velt_turn` once, behind what the
event loop has now; not with `setTimeout`, which waits), `bool gives_way()` (whether a long turn is
to end early for that), `done(i32 code)` (the program ended),
`take(u32 id, u32 out)` and `forget(u32 id)` (§1.4). `velt:out.exit(code)` throws (`process.exit`, a
panic): the instance is done then. velt_link exports `__stack_pointer` (so a host can check that
turns leave it where it was) from every browser module, and `velt_turn` and `velt_settle` from
one that runs tasks (the glue calls them only for such a program).
A host that keeps the instance after `main` (a Worker) holds the program open with a started
promise or a keep-alive reference while it calls entries of its own that spawn tasks, and drives
them with the same `velt_turn` / `velt_settle`.

### 2.6 Transfers (std's transfer map)

The copies made during one transfer of a value to another thread are std's, not the runtime's
(std/lang/hooks/transfer.velt, #3584; velt_common `std_hooks` `xfer_*`, lowered from velt_vir
`lower/transfer_map.rs`): a per-thread map from each counted object copied to its copy, so an
object reached twice is copied once and a cycle is copied as a cycle (#351, #352). Generated code
calls the hooks as it calls any std function. Sema loads the module only for a program whose live
code can start a transfer (velt_common `Construct::Transfer`: a `spawn`, sema's `Transfer` of a
stored value, `slotPut` / `slotTransfer`, `shared(x)`, a lock's callback, an async closure that
copies its captures); in any other no transfer is ever open, and lowering answers the calls below
other than the begins as outside a transfer (`xferFind` 1, `xferKeeps` 0, `xferDefer` 0,
`xferSuspend` 0), and leaves out `xferWatch`.

| Hook | Signature | Notes |
|---|---|---|
| `xferBegin` / `xferEnd` | `()` | bracket one transfer of a value to another task (the `TransferRoot` glue, a `thread_copy`); nest. The outermost `xferEnd` releases the deferred references (`xferDefer`) and forgets the copies |
| `xferFind` | `(usize obj) -> usize` | the copy of the counted object `obj` made in this transfer, 0 if none yet, or `1` outside a transfer. The clone glue of a counted object asks it before copying one whose count is above 1, the transfer glue before copying a still-shared one |
| `xferRecord` | `(usize obj, usize copy)` | `copy` is the copy of `obj` in this transfer, and of itself (a graph just copied and transferred next is not copied again); no-op outside one |
| `xferSuspend` / `xferResume` | `() -> u32` / `(u32 depth)` | set the transfer under way aside while user code runs (a class's own `clone()`), and continue it: in between nothing is looked up or recorded in it, and a transfer the user code starts gets a map of its own |
| `xferUnpark` | `(usize env)` | the transfer that made a function for a task is parked while that function is called with the arguments of the same transfer: compiled code sets `PARKED` to its environment and `DEPTH` to 0 in line. The constructor of an async closure's state, given that environment, goes on with it for the captures it copies; the called code's own transfers set it aside, and `xferUnpark` ends it then |
| `xferDefer` | `(usize obj, usize drop) -> u8` | the transfer gave up its reference to `obj` (replaced by a copy): `1`, and `drop` (the type's drop glue, `void (*)(void* slot)`) runs on it at the outermost `xferEnd`, so every object in the map stays alive with its count until then; `0` for a variable's cell the transfer watches and so holds itself, and outside a transfer (the caller releases it). |
| `xferWatch` | `(usize env, usize descriptor)` | a closure that changes what it captured is transferred: called in the transfer entry of its environment `env`, and in its clone entry with the low bit of `env` set. What it changes, and the environment where something else holds it too, is held until the outermost `xferEnd` and asked then, after all deferred releases; what the task that made it still holds is a panic naming the variable and the place of the change. The descriptor is static data (velt_vir `glue/closure_left.rs`, transfer_watch.velt `D_*`) |
| `xferDone` | `(usize cell, usize holds, usize trace)` | in the transfer of what a `spawn` is given: the function that spawns doesn't use the variable in `cell` again (`FnDef::let_go`), so its reference counts as one of the transfer's own when `xferWatch`'s objects are asked about. `holds`: in the cell are no counted objects (0), some (1) or functions too (2); while nothing else holds the cell those aren't reported either, nor what they may hold, but for the function's own variables that are in use, which it is told of last (4). `trace`: the trace glue of the cell's value, or 0. It releases nothing: at worst a report is left out |
| `xferSpawned` | `(u8 on)` | says what is transferred next, or that nothing more is said (0). 2: what the program puts in `shared(...)`; that is a copy by design, so `xferWatch` doesn't report the plain closures in it. 2 is also what a spawned async closure takes of its environment, which was asked about when that was handed over. 3: an argument the program gives its own `spawn`, and what is handed to a task by its type (a `TransferRoot` of a type without `any`, unless something was said of it), until `xferEndHanded` ends that transfer: only an arrow that changes its own object isn't reported there, as the two hold each other. 4: what a spawned call captured: every closure but such an arrow is asked about, also one the check saw cross. Lowered only where the type has a function; 3 of what isn't an argument only in a program with such an arrow |
| `xferKeepBegin` | `()` | `xferBegin` of a value a `read` callback keeps in its caller's containers (§9.1): when it is the outermost one, the transfer glue keeps the lock-set objects the reader did not make (the caller's) with one more reference instead of copying them |
| `xferShareBegin` | `()` | `xferBegin` of a value sema transferred out of a `read` callback into a container of the code outside every read (§9.1): when it is the outermost one, the transfer glue keeps an object the reader made and still references (`LOCAL`, count above 1) instead of copying it, through `lkShareMade`, and transfers its parts in turn; a copy it makes of what the reader shares with the value is transferred in turn, so it is no longer `LOCAL` either |
| `xferHereBegin` | `()` | `xferBegin` of a copy that stays on its thread (an explicit `clone()`, the captures an async closure copies for a call): when it is the outermost one, `DEPTH` has its top bit set until the end. Compiled code reads `DEPTH` in line: the clone entry of a closure's environment gives the copy variables of its own only in a transfer to another task |
| `xferBeginFn` | `(usize env)` | `xferBegin` of one function value, whose environment is `env`: when it is the outermost one, `FN` holds it until the end. Compiled code reads `FN` in line: the environment of a function that changes a variable it captured, and captured nothing that may lead to a function, is reached once in such a transfer and is not looked up |
| `xferKeeps` | `() -> u8` | 1 inside a transfer `xferKeepBegin` started, 2 inside one `xferShareBegin` started, else 0 |

The runtime never calls the map: generated code asks `xferKeeps` and passes the answer to read
mode's `lkLeave` (§9.1). std's catch (std/task/unwind.velt `caught`) closes what a panic
left open with `xferEndAll`; the deleted runtime's own catch was
armed only by `#task-catch`'s runtime variant, which no native build takes and
which is a stub on WebAssembly. The map's blocks are the C library's, outside the leak
counters; a thread keeps its transfer's block, with room for 1,024 entries, for the next one.

## 3. Results and errors

```c
typedef struct { int32_t code; uint32_t _pad; VeltStr message; } VeltErr;   // 32 bytes
// IoResult<T> = { VeltErr err; T value; }  -- value at offset 32 (T align <= 8)
```
- `code == 0`: success, `value` initialized (moved to the caller), `message` is empty static.
- `code != 0`: failure, `value` bytes are zero and must not be read or dropped; `message` is an
  owned string (drop with std's `strDrop`, `velt_hook_str_drop`).
- Sync functions write an `IoResult` (or a bare `VeltErr` status) to a trailing out-pointer and
  **return nothing** (§3.1); callers read `err.code` from the slot.
- `IoError.code` (a string in Velt): std's `errorCodeName` (std/native/error.velt) names a code.

| code | name | code | name |
|---|---|---|---|
| 1 | `ENOENT` | 9 | `EADDRINUSE` |
| 2 | `EACCES` | 10 | `EPIPE` |
| 3 | `EEXIST` | 11 | `EOF` |
| 4 | `EINVAL` | 12 | `ENOTSUP` |
| 5 | `EILSEQ` (not UTF-8) | 13 | `ENOTDIR` |
| 6 | `ETIMEDOUT` | 14 | `ENOTEMPTY` |
| 7 | `ECONNREFUSED` | 15 | `EISDIR` |
| 8 | `ECONNRESET` | 16 | `EBADF` (closed handle, §3.2) |
|  |  | 99 | `UNKNOWN` (other) |

### 3.1 Extern declarations must match exactly

`std/*.velt` binds runtime functions with `declare function`, which the compiler lowers like a
Velt function: scalars (`bool` = `u8`, `number` = `f64`, the sized integers) stay scalars; every
other value (string, array, struct, tuple, closure) is passed as a pointer to it; `Promise<T>`
is a `VeltFut*`; a non-scalar result becomes a **trailing out-pointer and a `void` return**. The
runtime's definitions must be exactly that signature: native linkers tolerate an ignored return
value or a `u64` where a 64-bit pointer is expected, but WebAssembly links only identical
signatures (wasm32 pointers are 32 bits). No runtime defines any of them any more:
`crates/velt_common/tests/std_externs.rs` checks that every declaration in `std/` is emitted
inline by the backends or replaced by lowering.

`declare host("m") function` (https://veltlang.com/docs/reference/host-functions/) is not this ABI
either: it is a WebAssembly import the JS glue provides, called with the signature velt_vir's
`vir/host.rs` states (rt_abi.md "Host values").

`declare c("lib") function` (docs/internals/design/c-ffi.md) is not this ABI either: it binds a C
library function, not the runtime, called with the target's C convention as the declaration
types it (velt_vir `lower/c_call.rs`). After a call of one declared with `{ errno: true }`, the
`int` that `__error()` (macOS), `__errno_location()` (Linux) or `_errno()` (Windows' C runtime;
`GetLastError()` for another Windows library) gives is stored into the thread-local value
`velt_tls_*_32_0` of std's `std/os/rt::OS_ERROR:I32` (crate::tls, velt_vir `c_abi::ERRNO_SLOT`),
which `lastOsError()` reads (`OS_ERROR.get()`). std's file-descriptor functions are such
declarations (std/fs/fd/posix.velt), with the guards a C call needs in Velt beside them.

### 3.2 Object handles

Runtime objects that Velt code holds (`VeltListener`, `VeltStream`, `VeltServer`, `VeltReq`,
`VeltResp`, `VeltChild`, `VeltFileReader`,
`VeltFileWriter`, `VeltJson`) are **`uint64_t` handles**, 0 = none. Velt has no
pointer type, so `std` stores them in `u64` fields and passes `u64` arguments; the runtime takes
and returns the same `u64`, in argument lists, results and result slots alike.
- Handles that `std` wraps in **Copy structs** (`VeltListener`, `VeltStream`, `VeltChild`,
  `VeltFileReader`, `VeltFileWriter`) are keys into runtime handle tables
  (a generation, shard and slot), because Velt code may hold several
  copies: releasing one (`close`/`free`) makes every copy dead. Later operations fail with `EBADF`
  (code 16, "handle is closed"), sync accessors return their documented empty value (port 0, pid 0,
  exit code -1, empty address), and releasing again is a no-op; a stale handle never reaches a newer
  object. In-flight operations hold their own `Arc`, so the object lives until they finish.
- The others are the object's address (a `u64`): an
  `Arc` (JSON nodes) owned by a class whose `dispose()` releases it exactly once. std
  keeps every handle in a `private` field (the standard library may use the private members of
  its own types), so user code can neither build nor read one.

## 4. Byte buffers and string arrays

```c
typedef struct { uint8_t* ptr; uint64_t len; uint64_t cap; } VeltBytes;     // a u8[] (Vec<u8>)
typedef struct { VeltStr* ptr; uint64_t len; uint64_t cap; } VeltStrArray;  // Vec<VeltStr>
```
Heap buffers come from the rt allocator (`velt_heap_alloc(cap, 1)` / `(cap*24, 8)`), so generated
code may adopt them as `u8[]` / `string[]` storage. `VeltBytes` is not a `VeltStr` (strings have
their own forms); functions taking one never accept the other.

A string's UTF-8 bytes (`std/lang/bytes/encodings.velt`) and bytes as a string, strictly
(`std/lang/bytes/utf8_text.velt`, `EILSEQ` if invalid), are Velt code.

## 5. std/fs

No runtime has file functions: velt/fs is std code on every target. A native build calls
std/fs/rt_sched.velt and a WebAssembly build std/fs/rt_wasi.velt (`#fs-rt`), which share whole
files (std/fs/rt_files.velt) and directories (std/fs/rt_dirs.velt). Each async form is a job of
the executor's blocking pool. On WebAssembly's one thread the job runs at once and gives its
result at the task's next poll.

Reading, writing and appending whole files, `stat`, `lstat` and `exists` are `#fs-whole`'s:
std/fs/whole/posix.velt over the C library's descriptors (`#fs-file-calls`: `#fd-system`'s on
macOS and Linux, std/fs/fd/wasi.velt's over wasi-libc under WASI), whole/win32.velt over
`CreateFileW`, `ReadFile`, `WriteFile` and `GetFileInformationByHandle`, and whole/none.velt
under a JS host, where each fails with `ENOTSUP` and nothing exists. Errors are Node's, and text
is decoded with an invalid sequence as U+FFFD, as Node decodes it.

Listing a directory (plain and with each entry's type), making one and removing a file, a link
or a tree are `#fs-tree`'s: std/fs/tree/posix.velt over the C library's `opendir`, `readdir`,
`mkdir`, `rmdir` and, for a tree, `openat`, `fdopendir` and `unlinkat` (`#fs-file-calls` too);
tree/win32.velt over `FindFirstFileExW` and `CreateDirectoryW`, and tree/win_remove.velt, which
lists a directory from its handle, opens each entry relative to it with ntdll's `NtCreateFile`
and deletes it on its handle; tree/none.velt under a JS host (`ENOTSUP`). The names are sorted
by code point, and an entry's type comes with the listing (`d_type`, or Windows' find data):
only an entry of unknown type costs an `lstat`. On every system a tree is removed without
reaching anything through a link, also one that takes a directory's place during the removal.
Under WASI, wasi-libc's errno numbers are read as Linux's (std/ffi/errno_wasi.velt) and its
`d_type`s given as Linux's.

Renaming, copying and the links (`rename`, `copyFile`, `symlink`, `readlink`, `realpath`) are
std code in a native build too (`#fs-paths`: std/fs/paths/posix.velt over the C library's
`rename`, `symlink`, `readlink` and `realpath`, with `copyFile` done as libuv's
`uv_fs_copyfile`, `st_size` bytes of data: a read and write loop on macOS (paths/darwin.velt;
`ENOTSUP` for a source of another kind, as libuv's `sendfile` there) and `copy_file_range` or
the loop on Linux (paths/linux.velt); paths/win32.velt over
`MoveFileExW`, `CopyFileW`, `CreateSymbolicLinkW`, the reparse point `DeviceIoControl` reads
and `GetFinalPathNameByHandleW`, as libuv uses them), with Node's messages. WebAssembly builds
have them as std code as well (std/fs/rt.velt calls `#fs-paths`, the async forms running the
sync code): under WASI paths/wasi.velt over wasi-libc's `rename`, `symlink`, `readlink`,
`realpath` and, for `copyFile`, `open`, `fstat`, `ftruncate`, `read`, `write` and `unlink`
(libuv's steps without permissions or clones), WASI's errno numbers read as Linux's
(std/ffi/errno_wasi.velt); under a JS host paths/js.velt, where each fails with `ENOTSUP`.
Neither runtime has functions for them.

Error messages are Node's: `<CODE>: <description>, <syscall> '<path>'` (plus ` -> '<to>'` for
`rename`/`copyfile`/`symlink`), e.g. `ENOENT: no such file or directory, lstat 'x'` from
`rmSync`; the file streams' `open_read`/`open_write` (§14.7) use the same form. A failed read or
write of an opened file names no path (`EISDIR: illegal operation on a directory, read`), and a directory opened as a file is
`EISDIR` on every system (Windows reports access denied).

## 6. std/net (TCP)

Native programs' TCP sockets are std's, on the executor's reactor (std/net/tcp_sched.velt); TLS
is Velt's over them (§14.8), and so is the listener `velt dev`'s supervisor hands over (§13.1).
WebAssembly programs have no network: std/net/rt_none.velt, `#net-tcp`'s default variant, answers
with the same names and signatures and calls no runtime function. Connecting and listening fail
with `ENOTSUP` (`fetch failed: WebAssembly programs have no network access`), so no stream or
listener ever exists: an operation on one fails with `EBADF` (`handle is closed`), as for a closed
handle. No runtime has a function here.

## 7. HTTP (no runtime functions)

The HTTP client (std/net/http/fetch/client) and server (packages/http-server) are written in Velt
on std/net's sockets (§6; TLS in Velt, §14.8): the runtime has no HTTP of its own. Under `velt dev` a server
joins the graceful stop through velt/dev (std/dev, §13.2), which has no runtime functions.

## 8. Process

The process's end is std's `processExit` (rt_abi.md "Control"); no runtime exports one.

The command-line arguments (`argv()`, `args()`, Node's `process.argv`) are std code
(std/process/args_read.velt), which reads them from the OS (`#args-sys`: `_NSGetArgv` on macOS,
`/proc/self/cmdline` on Linux, `GetCommandLineW` split by the C runtime's rules on Windows, WASI's
`args_get`; none in the browser). A program velt runs in its own process (`velt dev`, the
generator host) gets them in `VELT_ARGV` (each argument as its length in UTF-8 bytes, `:` and
its text); `velt run`, `velt test` and `velt dev` pass Node's `process.argv[1]` in
`VELT_SCRIPT`. std's reads of the environment leave both out until the program sets or removes
one itself, and so do the environments of the program's child processes. The lists are read once
per process, on first use, and kept in a block of the C library's (std/process/args_keep.velt) by
a prebuilt hook module loaded on demand (std/lang/hooks/process_argv.velt: `process_arg_count`,
`process_arg_at`), which programs reach by role, one argument at a time (std/lang/hooks/
process.velt `argList`). That first read takes velt's two variables without the environment's
lock; std's `setEnv` and `removeEnv` keep it out while they change the environment, and keep
velt's two variables as they were for it (`process_args_change`), so no change of the environment
overlaps it.

`process.memoryUsage()` is std code on native targets (`#memory-sys`: std/process/
memory_linux.velt reads `/proc/self/statm`, its resident pages and, for `heapUsed`, those no file
backs; memory_darwin.velt `task_info(TASK_VM_INFO)`'s `resident_size` and `phys_footprint`;
memory_win32.velt kernel32's `K32GetProcessMemoryInfo`, `WorkingSetSize` and `PagefileUsage`).
On WebAssembly both figures are the linear memory's size (std/process/memory_wasm.velt), which
std reads with WebAssembly's `memory.size` instruction (rt_abi.md "WebAssembly's instructions");
the WebAssembly runtime has no memory externs.

Whether a file descriptor is a terminal (Node's `tty.isatty`) is std code on native targets
(`#tty`: std/process/tty_posix.velt over `isatty`, tty_win32.velt over `GetConsoleMode`, each
cached for 0, 1 and 2); under WASI it is tty_posix.velt over wasi-libc's `isatty`, and under a JS
host no descriptor is a terminal (std/process/tty_wasm.velt). No runtime has an extern for it.

The environment and the working directory are std code on native targets: `#env-sys`
(std/process/env_posix.velt over `getenv`/`setenv`/`unsetenv` and `environ`, under one std lock;
env_win32.velt over Win32's wide functions) and `#cwd-sys` (cwd_posix.velt, cwd_libc.velt over
`getcwd`/`chdir`, cwd_win32.velt). Under WASI they are the same std code over wasi-libc
(env_wasi.velt: env_posix.velt with 4-byte table entries; cwd_wasi.velt: cwd_libc.velt
changing to wasi-libc's `realpath` of the path, so `cwd()` reads back canonical, and ""
refused); under a JS host the variables are the glue's
`velt:env` table (velt_web.mjs `envHost`), which starts empty (env_js.velt), and the working
directory fails with `ENOTSUP` (cwd_js.velt).
The environment's module loads on demand (std/lang/hooks/process_env.velt, `process_env_read`).
The WebAssembly runtime has no environment or working-directory externs.

`Date.now()` and `performance.now()` are std hooks (`dateNow`, `perfNow`,
std/lang/hooks/clock.velt over `#clock`: `clock_gettime`, the performance counter and
`GetSystemTimePreciseAsFileTime` on Windows, WASI's `clock_time_get`, a JS host's `velt:clock`),
which lowering calls; `velt_main` stamps `performance.now()`'s time origin first (`clockStart`).
Neither runtime has clock functions.

## 9. Shared state and helpers (sync)

`shared<i64>`'s `add`, `get` and `set` have no runtime functions: lowering emits them inline as
`velt_atomic_*` externs (rt_abi.md "Atomics"). Neither have a `shared<T>`'s reference count
(its box's first word, a `u64`) or its changes (#2196): a new reference is an atomic add of 1,
Relaxed (like `Arc`), and a count that was past `isize::MAX` stops the program (`panic: reference
count overflow`, exit 101); a dropped reference is an atomic subtract of 1, Release, and the
owner that takes it to 0 runs an Acquire fence, then drops the value and frees the box (velt_vir
`glue/rc.rs`), with no runtime call.

A `Mutex`'s and an `RwLock`'s locks and read mode are std's hooks on every target (no runtime
has a copy; on WebAssembly's one thread a lock that would wait is a deadlock's panic, std's
`#word-wait`). Lowering calls them as below, an address passed as a `usize`. An `RwLock<T>`
starts with its lock words, 19 words (152 bytes), align 8, then the value, then `suspects`
as a `Mutex`'s (std `prelude/rw_lock.velt`; §9.2); zero is unlocked and biased, as its zero value makes them.

| Hook (std/lang/hooks) | Signature | Notes |
|---|---|---|
| `mutexLock` / `mutexUnlock` (mutex.velt) | `(u64* lock)` | `m.with(f)` = lock; call f; unlock. The `Mutex<T>` lock word is 8 bytes, align 8, inside the shared object, unlocked at 0, with nothing to destroy; after the value is the word `suspects`, the set of the cycle collector's that the lock keeps (cycles.md; 0: none). A compare-and-swap of the whole 64-bit word (bit 0: held; bit 1: threads may be parked on it), and the slow paths of mutex_slow.velt (spin, then park in park_table.velt's queue of the word's address; the unlock wakes the first parked thread, and about every half a millisecond hands the lock straight to it, so it cannot starve). Blocks the thread; bodies must not await. |
| `mutexLockChecked` (mutex_slow.velt) | `(u64* lock)` | the lock from code that may run in read mode (§9.1): there it stops the program before locking |
| `rwRead` (rw_read.velt) | `(u64* lock, u64 reader) -> u64 how` | `rw.read(f)`: the lock shared with other readers; the thread is in read mode (§9.1) until the unlock, which takes `how` back. `reader` is `how & ~7` of an earlier `read` or `write` in the same call of the calling function (never across an `await`: the task may continue on another thread), else 0 |
| `rwReadUnlock` (rw_read.velt) | `(u64* lock, u64 how)` | the end of the read that returned `how`, on the same thread (callbacks never await) |
| `rwWrite` (rw_write.velt) | `(u64* lock, u64 reader) -> u64` | `rw.write(f)`: the lock exclusively; in read mode it stops the program before locking (§9.1). `reader` as for `read`; the result is this thread's reader state, for the unlock and later calls |
| `rwReadInTurn`, `rwReadInTurnUnlock` (rw_turn.velt) | `(u64* lock, u64 reader) -> u64 how`, `(u64* lock, u64 how)` | `rw.read(f)` and its end in a program whose readers take turns (§9.1): `rwRead`, then the program's one turn, which a nested read gives up while it waits for its lock |
| `rwWriteUnlock` (rw_write.velt) | `(u64* lock, u64 reader)` | the end of the `write` that returned `reader` |
| `lkMode` (read_mode.velt) | `() -> u8` | 1 when this thread is in read mode (a thread-local read, §9.1) |
| `lkCallerMode` (read_mode.velt) | `() -> u8` | `lkMode` in a program with a call that runs for the caller (`lkAsCaller`): 2 in such code |
| `lkAsCaller` (read_mode.velt) | `(u64 to) -> u64` | a `read` callback calls code the compiler can't see (an interface's method) that is given only what the code outside every read holds: until the depth it returns is put back, `lkCallerMode` is 2 at this read depth (`to` `u64::MAX`) or at depth `to`: such code counts as outside a read, and frees what goes last once the reads end (§9.1) |
| `lkLeave` (read_mode.velt) | `(u64* count, void* obj, void (*drop)(void** slot), u8 keeps)` | the reader's own lock-set object `obj`, whose count word is at `count`, is transferred out of a `read` callback: clears `LOCAL` unless the frame it goes to still runs in read mode, that frame being `lkLeaveTo`'s number of callbacks out (1 by default: a nested `read`'s result stays the outer reader's). `keeps` is std's `xferKeeps` for the transfer under way (§2.6), which the caller asks. One the readers still reference (its count above 1) that a nested `read` stores into code outside every read, or that a `read` stores into the caller's containers (`keeps` 1: a transfer std's `xferKeepBegin` started), keeps `LOCAL` until the thread's outermost read ends (the callbacks may still change it), with one more reference meanwhile, which `drop` (its drop glue) releases once the bit is cleared; transferred again before then, at any depth, it stays so (its count never drops to 1, so a transfer to another thread copies it) (§9.1) |
| `lkKeepMade` (read_mode.velt) | `(u64* count)` | a transfer started by std's `xferKeepBegin` moves the reader's own object whose count word is at `count`, which the reader may still reference: going to a frame more `read` callbacks out than `lkLeaveTo` says, its count becomes 1 (the caller's reference) without `LOCAL`; otherwise, and for an object `lkLeave` already left the readers' own, the count stays, and `lkLeave` decides (§9.1) |
| `lkShareMade` (read_mode.velt) | `(u64* count, void* obj, void (*drop)(void** slot))` | a transfer started by std's `xferShareBegin` keeps the reader's own object `obj`, whose count word is at `count`, which the reader still references: going to a frame still in read mode (`lkLeaveTo`) it stays that reader's own, counted; going to code outside every read it gets `STORED` next to `LOCAL`, so a change through the readers' references stops the program (`lkWrite`), and holds one more reference until this thread's outermost read ends, when both bits go and `drop` (its drop glue) releases that reference; one a store already left the readers' own (`lkLeave`) stays so (§9.1) |
| `lkKeptAgain` (read_mode.velt) | `(void* obj) -> u8` | a transfer started by std's `xferKeepBegin` keeps the object `obj`, which the readers still reference, as itself: 1 when a store in this thread's reads kept it already (its parts were kept then and are not counted again), else 0, and it is recorded until the outermost read ends (§9.1) |
| `lkKeptBefore` (read_mode.velt) | `(void* obj) -> u8` | 1 when a store in this thread's reads already kept the object `obj` as itself (`lkKeptAgain`): moved on again (its count back at 1), its parts are not kept, and the caller's objects among them not counted, a second time (§9.1) |
| `xferKeepShared` (read_mode.velt) | `(u8 enter)` | such a transfer goes into (`enter` 1) or comes out of (0) the parts of an object the readers still reference, kept as itself: `lkLeave` keeps those parts the readers' own until the reads end, also one referenced only there, since the readers may still change them through it (§9.1) |
| `lkLeaveTo` (read_mode.velt) | `(u64 levels) -> u64` | the transfers that follow move into a frame `levels` `read` callbacks out from the running one (`u64::MAX`: code outside every read; `0`: the running callback itself, so the object stays the reader's own and keeps `LOCAL`, for a copy lent to a method of the lock's value or of a temporary the reader made), for a store into a container a nested callback captured; returns the number it replaces, which the caller puts back after them (§9.1) |
| `lkWrite` (read_mode.velt) | `(u64* count)` | a write of the lock-set object whose count word is at `count`: stops the program in read mode unless the reader made the object (§9.1) |
| `freeAfterReads` (read_mode.velt) | `(void* obj, void (*drop)(void** slot))` | the last reference to the lock-set object `obj` (count still 1) went in code changing the caller's containers inside a read: `drop` (its drop glue) frees it now, or in read mode once this thread's outermost read ends (§9.1) |

### 9.1 Read mode (`RwLock.read`)

Readers of an `RwLock<T>` run on many threads at once without copies or atomic counts. The
*lock set* is the counted types a `T` of some `RwLock` can reach (velt_vir `boxing/locks.rs`;
an `RwLock` whose `T` reaches a function or interface value, a class in a hierarchy, a weak-capable
or proxiable type, or a promise has no such readers: its `read` takes the lock exclusively).
Threads that nest such reads in opposite orders would wait for each other for ever: the last of them to
wait finds that each waits for a lock the next one holds (`waitAlone`, rw_write.velt) and stops the program.
Between `rwRead` and its unlock the thread is in *read mode*, and the code it runs
counts and writes lock-set objects by these rules, inline (velt_vir `rc.rs`):
- bit 62 of a lock-set object's count word, `LOCAL`, marks an object made in read mode: only this
  reader reaches it. A count compares and decrements without the bit. A transfer that moves one
  out of the callback (its result) clears it;
- a reader counts (retains, releases, tests for uniqueness) only `LOCAL` objects; the others (the
  store) it borrows, so their counts stay what the last writer left. No writer runs meanwhile;
- a reader writes only `LOCAL` objects: anything else calls `lkWrite`, which stops the
  program (sema rejects the writes it can see);
- a reader takes no lock exclusively: `rwWrite` and the checked `Mutex` lock
  (std's `mutexLockChecked`, which code not known to run outside read mode calls instead of a plain lock) stop the
  program in read mode, since the inner callback could not tell the store's uncounted objects
  from what it changes (sema rejects the ones written in a `read` callback's body);
- a reader starts no promise or task (`schedStart`, `schedSpawn` stop the program in
  read mode once the program has made an `RwLock`): what it holds would outlive the callback
  without leaving through its result;
- what the callback returns leaves by these rules too (velt_vir `async_fn/sync.rs`), before the
  unlock, whatever the calling code's mode: an object it shares with the store is copied, never
  moved out;
- the caller's containers (places rooted in a variable a `read` callback literal captured from code
  outside read mode, velt_vir `Work::ReadOwn`, also through each `read` callback around a nested
  one, `leave_levels.rs`; that code is also a function instance counting by the counts outside read
  mode, `Work::Deferred`, which a reader calls to change the caller's containers, and code whose
  mode is asked when the thread is outside read mode as the literal is evaluated) hold no store
  object and are counted by the counts outside read mode. What a store, a `push` or a method or
  function changing one (velt_vir `LkMode::Deferred`) keeps there gets a reference by those counts
  when it is a place the caller holds already (also a reader's variable borrowing one; what comes
  from the store sema copies), so it stays the same object; anything else is a copy of what the
  reader did not make. A value sema transferred into such a container (velt_vir leave_levels.rs
  `share_dest`) stays itself when the reader made it, by a transfer std's `xferShareBegin`
  starts: it becomes the caller's, its parts are transferred in turn (what the reader shares with
  the value becomes a copy), and the reader's other references borrow it uncounted. A value the
  reader made that holds what the caller holds is kept by a transfer std's `xferKeepBegin`
  starts: the caller's objects get one more reference and stay themselves, and what the reader made
  becomes the caller's. A container of the reader's that such a method or function may change is
  counted by those counts for the call and handed back after it, or, when its type is outside the
  lock set and holds lock-set objects (a class's `Item[]`, a `Map`), passed as a copy of what the
  reader did not make, dropped by those counts after the call. What leaves one (an element removed,
  the old value a store replaces, such a method's or function's result) loses its reference by those
  counts, and a lock-set object whose last reference goes is handed to `freeAfterReads`
  with its drop glue: the reader may still point at it uncounted, so it is freed when the thread's
  outermost read ends (at once outside read mode; the glue releases a reference, so one stored again
  meanwhile lives on). A result the reader keeps is borrowed uncounted from then on, as the store's
  objects are, unless the reader made it (`LOCAL`).

- code a reader calls without seeing it (a subclass's or an interface's method, a function value, a
  member of an `any`, a generator made outside) is built once and asks its mode. Given what the
  caller holds, it runs for the caller: the callback sets `lkAsCaller` around the call, `lkCallerMode`
  is 2 there, and the code counts as outside read mode, its last references handed to
  `freeAfterReads` (velt_vir `rw_calls/as_caller.rs`). It may meet no object of the store: in a
  program where such a call is given one too, or returns what can't be handed to the reader, or a reader
  changes an object that may be the caller's or its own (velt_vir `rw_calls/whose.rs`), readers take
  turns (`Boxing::reads_mixed`): all code counts as outside read mode, the locks stay shared, and a
  callback runs while its thread holds the program's one turn (`rwReadInTurn`). The thread gives it up
  while it waits for the lock of a nested read, so that reads of two locks in opposite orders don't
  wait for each other. A `with` and a `write` stop the program there as in any read.

Code whose mode is fixed counts without asking: functions only called directly from outside read
mode (and `with` / `write` callbacks, which never run in read mode) count by the counts outside read
mode; functions only called directly from a `read` callback literal use read mode's rules.
Everything else (callbacks given as values, closures that may outlive the call, polls, glue in
tables) asks `lkMode` once per call.

### 9.2 How `RwLock` readers go in

The lock is *biased* (Dice and Kogan, "BRAVO: Biased Locking for Reader-Writer Locks", 2019) until
it is written: a reader names the lock in a slot of its own thread (a cache line no other thread
writes, std/lang/hooks/rw_reader.velt) and checks that no writer came, so readers on many threads write
nothing they share. A writer *revokes* the bias: it sets the lock's state and waits for the slots
naming the lock to clear, then takes the lock's underlying reader-writer lock (rw_lock.velt, parking_lot's
`RawRwLock`) exclusively. While it waits the state says so (revoking): one writer revokes at a time,
and another writer, holding the underlying lock or not, writes only once the state says the bias is
revoked, and waits for the revocation without holding the lock. Each change of the state has one
owner (biased to revoking: the revoker's compare-exchange; revoking to revoked: that revoker;
revoked to biased: a reader's compare-exchange), so a revoker held up for any time never takes a
later revocation for its own. It never waits for the slots while holding the underlying lock: a
reader in a slot may be nested in a read of another lock whose writer waits for this writer's
readers. A reader that biased the lock again before the writer took it (its revocation was old
enough) makes the writer let the underlying lock go and revoke once more. From then on readers take
the underlying lock shared, so they still run at once and a lock written often costs about what a
`Mutex` does, until a reader holding it finds the revocation old enough and biases the lock again. A
writer blocked on the underlying lock holds new outermost readers back, so writers don't starve,
while a read nested in another goes past it (a recursive shared lock), so readers nesting reads of
two locks in opposite orders never wait for each other's writers. How long a revocation lasts adapts
to how long the bias before it lasted (at most 10 ms). The lock words are the underlying lock, then
(on the next 128-byte line, which only revocations write) the state. On a native target all of this
is std's (std/lang/hooks/rw_read.velt, rw_write.velt, rw_reader.velt and read_mode.velt, compiled
into the prebuilt object of mutex_slow.velt); WebAssembly keeps a copy for one thread
(#4079).

A thread waiting for the underlying lock backs off exponentially between tries (about 0.5 µs
doubling to 35 µs, yielding each time, blocking after about 0.7 ms): a waiter that tries takes
the line from the holder, so short callbacks taking turns run several in a row on one core.
Generated code passes each lock call the reader state an earlier one in the same call of the
function returned, so the common reads and writes run without a
thread-local lookup or a call.

## 10. Output with many tasks

`console.log` from tasks uses per-thread stdout buffers, std's on a native target
(std/lang/hooks/stdout_buffer.velt, #2196; the runtime has none): the executor in Velt publishes a
thread's buffer into the shared stdout buffer at the end of a poll and at every hand-off
(`publishOutput`), so output order follows causality (`log a; await x; log b` prints a before b
even if the task moved threads) and lines from different tasks never interleave mid-line (a full
thread buffer is published only through its last newline; only a single line longer than 1 MiB
may be split). Buffered output reaches the OS when buffers fill, when a worker goes idle (so
servers logging to a pipe show output promptly, `flushIdle`), before stderr writes, on
`flushOutput`, and at every exit Velt code reaches (`flushForExit`, which lowering calls; `velt
dev`'s stop of a server is one, std/dev/stop.velt). An exit the runtime takes by itself (a fatal
error inside the runtime's Rust) flushes through the end of the process: std registers its flush
with the C library's `exit` (`__cxa_atexit`), and on Windows, which ends the process with
`ExitProcess`, as the exiting thread's fiber-local callback; the runtime's message comes first
there. The dev JIT registers it too: its code stays mapped for the rest of the process. Under
WASI std's writer has one buffer (stdout_buffer_one.velt: nothing to publish, no lock) and
registers the same flush with wasi-libc's `exit`; a JS host has no C library, so every end of
the program flushes first there (out_js.velt, exit_js.velt, the turns' `ended`).

## 11. Worked example (what lowering emits)

As emitted for WASI (a JS host's `velt_main` hands the root to `schedHostMain`, §2.5). On a
native target the calls of `schedSleep`, `schedSpawn` and `schedBlockOn` are the
executor's hooks `sched_sleep`, `sched_spawn` (the same arguments and the result's transfer glue,
null here) and `sched_block_on` (the same arguments).

```c
// async function add1After(a: i64, ms: i64): Promise<i64> { await sleep(ms); return a + 1; }
typedef struct { int64_t result; uint32_t tag; int64_t a, ms; VeltFut* sleep; } Add1After;
uint32_t add1After$poll(void* s, void* cx) {
    Add1After* st = s;
    switch (st->tag) {
    case 0: st->sleep = schedSleep(st->ms); st->tag = 1; /* fallthrough */
    case 1: if (!st->sleep->poll(st->sleep, cx)) return 0;
            st->sleep->drop(st->sleep);
            st->result = st->a + 1; st->tag = 2; return 1;
    }
}
void add1After$drop(void* s) { Add1After* st = s; if (st->tag == 1) st->sleep->drop(st->sleep); }

// const h = spawn(add1After(41, 5)); ... await h
Add1After init = { 0, 0, 41, 5, 0 };
st->h = schedSpawn(add1After$poll, add1After$drop, &init, sizeof init, 8, sizeof(int64_t), NULL);
... if (!st->h->poll(st->h, cx)) return 0;
    int64_t v = *(int64_t*)((char*)st->h + 16); st->h->drop(st->h);

// async function main() { ... }   →   int32_t velt_main(void) {
//     Main m = {0}; schedBlockOn(main$poll, &m); return 0; }
```

## 12. Strings & JSON

Implemented in std (std/lang/hooks/str_core.velt, std/lang/string/; the runtime keeps no string
code), tested by std's tests (`velt test std/`) and the goldens against Node. Strings are `VeltStr`s in canonical WTF-8 (UTF-8 that may
hold lone surrogates; forms in rt_abi.md "Strings").

**Ownership conventions of this section.** Input strings are borrowed (`const VeltStr*`, caller
keeps ownership). Every `VeltStr* out` receives a string the caller owns and drops with
std's `strDrop` — but a result that is a sub-range of a **static/borrowed** input may itself
be borrowed from it (static form, same lifetime as the input, drop is a no-op), exactly as
std's `strClone` keeps static strings static. A result equal to a whole heap input shares it
(count +1); other results are fresh (inline when ≤ 23 bytes).

### 12.1 String builder

```c
typedef VeltStr VeltStrBuf;   // same layout; any owned VeltStr is a valid builder
```
Template literals, `a + b + c` chains and generated `JSON.stringify`/print glue build with one
builder: O(total length), amortized doubling. A push appends in place to an inline builder with
room or a heap buffer with count 1; anything else (static text, a full inline string, a shared
buffer) first moves the text to a fresh buffer, so a push never changes another copy of the
string. `finish` moves the text out (a heap result of ≤ 23 bytes becomes inline, freeing the
buffer).

Appending to a variable or field (`s += x`, `s = s + x`, `` s = `${s}${x}` ``, where the old
value of `s` is dead after the assignment) uses the same in-place path on `s` itself: the text
after the leading `s` is pushed straight onto `s` when no part of it can throw. Otherwise every
part is evaluated first (each held against the parts after it) and then pushed onto `s` when
every formatted part is a number or a boolean (#5348), else the text is built into a builder of
its own and appended with std's `strAppend` (rt_abi.md); either way a throwing part leaves `s`
unchanged. When the text may change `s` (it reads `s`, or calls code that could reach it),
lowering shares the old value before evaluating it and puts it back afterwards, which leaves the
count at 1 again unless the text kept a copy; a part that may be `s` itself (`same.s`,
`c ? s : t`) is held against both putting the old value back and the parts pushed before it. A text with `s` itself as a part
(`s += s`) is built apart too: its value held would be a second reference to the buffer, which
the first push would copy instead of using its room. Every push ends in one append
routine (std's `append`, std/lang/string/append.velt, for `s += t` and every builder), which
keeps the string's UTF-16 unit count, lone-surrogate count and form up to date per append in O(1) (the appended
text's counts come from its value when it is a string, as in std's `strAppend`).
Appended text lying in the target's own buffer (the target itself, a share, an uncounted copy or
a static-form view of it) is copied out before the buffer grows, moves behind a header or has a
surrogate pair joined at its end.

**Inline appends (#1677).** `JSON.stringify`'s glue appends ASCII literal text (up to 32 bytes)
without a call when it can: when bits 62 and 63 of `w2` are clear (a heap string, not a slice)
and the text fits (`(w1 as u32) + n <= w2`), it stores the bytes after the text and adds
`n * 0x1_0000_0001` to `w1`; otherwise it calls std's `strPushByte` / `strPushText`. It
does not check the buffer's count: that builder is fresh and no other code reaches it before
`finish`. So the heap form's `w1`/`w2` layout is part of this contract. std's calls of
`strPushByte` with a constant ASCII byte (the JSON writer's quotes, signs and points)
take the same path, with the call when it fails; a byte known only at run time (cold code: the
start-up CPU check, the inspect hooks' digits) keeps the call. std passes that function only
builders, whose bytes after the text are theirs (a string `toString()` shared ends at or before
the builder's text, and every other append checks the count).

**Words appended inline (#1982).** std's intrinsic `strbufPushAsciiWords(buf, w0, w1, w2, len)`
(numbers as text, std/lang/number) appends up to 24 ASCII bytes held in three words the same
way, with room for all 24: when the builder is a plain heap string with
`(w1 as u32) + 24 <= w2`, it copies the 24 bytes after the text and adds `len * 0x1_0000_0001`
to `w1` (the bytes past the new end are spare capacity). An inline ASCII builder (byte 23 is
`0x80 | n`, its bytes past `n` are 0) with `n + len <= 23` gets the words shifted `n` bytes on
and OR'd into its own, and byte 23 becomes `0x80 | (n + len)`. Otherwise it calls std's
`strPushWords` with the words by value. Like the literal appends, it does not check
the buffer's count, for the reason given there.

**Invariant:** a count-1 buffer is appended to or adopted (and so possibly reallocated, and for
an adoption its text moved within it) only while no borrowed static-form view into it is live.
The only such views are the JSON reader's borrowed keys (§12.3), which point into the
source text; generated decode glue never appends to the text it is reading, and a template
literal adopts only a call's result that it owns. Appended text may lie in the target's own
buffer (a share, an uncounted copy or a static-form view of it): it is copied out before the
buffer grows. An adopted string's head must not lie in its buffer.

**Lowering's builder is std's (#2196 track K, S4 step 3).** Templates, chains of `+` and the
glue of printing and `JSON.stringify` call std's `strbufNew`, `strbufAdopt`, `strbufFinish`,
`strPushText`, `strPushWords` and `strPushByte` (std/lang/hooks/str_core.velt, prebuilt;
std/lang/string/builder.velt and builder_push.velt), `strAppend` for a string piece and
`strDrop` for an abandoned builder. Each takes the builder by its address and gives a string
result through the trailing out-pointer; the words go in as an inline string of their own. A
boolean is one of the two literals. std's own builder calls use the same functions (a builder is
a `Mut<string>`, or a `string` parameter passed on to one), and these besides:

| Function | Notes |
|---|---|
| `strbufNew(cap): string` | `cap` = initial capacity hint (≤ 23: starts inline, else allocates up front) |
| `strbufAdopt(part, head, cap, out): bool` | a builder holding `head + part` in `part`'s own buffer, grown to `cap` (clamped like `strbufNew`'s hint): true when `part` is the only reference to a heap buffer of its own (not a slice, literal or inline string) whose layout fits the result, and `head` has no lone surrogate; `out` is then the builder and `part` empty. Otherwise false and nothing changes. `head` must not lie in `part`'s buffer. Template literals use it for a long fresh part; `part` must be the caller's own place (a `let`), not a copy |
| `strAppend(b, s)` | `s` may be `b` itself or lie in its buffer |
| `pushText(b, at, len)` (builder_push.velt) | the bytes at address `at`: the low 32 bits of `len` are the byte count; the high 32 bits equal to it say the text is ASCII (not scanned), anything else has it counted |
| `pushU8s(b, bytes, len, units)` (builder_push.velt) | the first `len` bytes of a `u8[]` (canonical WTF-8 Velt code built, e.g. std/encoding/json/writer.velt); `units == len`: ASCII, not scanned; all ones: counted; otherwise the unit count of text with no lone surrogate |
| `inspectStr(b, s)`, `inspectKey(b, s)` (std/lang/hooks/inspect.velt, lowered) | a string as `console.log` shows it inside a container (Node's `util.inspect` quoting and escaping, std/lang/hooks/inspect_quote.velt), and an object key: bare if it matches `[A-Za-z_][A-Za-z0-9_]*` (Node quotes `$`), else quoted like a string |
| `strPushByte(b, c)` | punctuation |
| `strbufFinish(b): string` | moves the text out; `b` becomes empty (reusable, nothing to free) |
| `commitBuilder(b, n, ascii)` (builder.velt) | the `n` bytes written after the text, in the builder's spare room (a unique heap buffer), become part of it: UTF-8, ASCII when `ascii` (not counted then) |

### 12.2 String methods

**Indexing model**: indexes and lengths are **UTF-16 code
units**, as in JavaScript (they agree with `s.length`). An ASCII string works on its bytes, whose
offsets are its positions; another string works on its WTF-8 bytes and translates positions at
entry and exit (rt_abi.md "Breadcrumbs"). A position may fall between the two halves of a pair:
`slice` there re-encodes the half as a lone surrogate (`"😀".slice(0, 1)` is `"\uD83D"`), and a
needle that starts with a lone low surrogate or ends with a lone high one also matches half of a
pair (`"😀".indexOf("\uDE00")` is 1), searched in code units. `split("")` and
`replaceAll("", x)` work per code unit, splitting pairs. A string may hold lone surrogates
(rt_abi.md "Strings"): the pieces of a built result join a high surrogate meeting a low one into
the pair; number parsing and `localeCompare` read each as U+FFFD. "Omitted" JS arguments are
passed as the value given in Notes.

The searches, `split`, `trim` / `trimStart` / `trimEnd`, `replace` / `replaceAll`, `repeat`,
`padStart` / `padEnd`, the code points of `for (const c of s)`, the case mapping (which keeps
lone surrogates, #2196) and `Array<string>.join` (std/lang/string/join.velt, #2196: the lengths
summed first, then the result written once at its size) are Velt code (std/lang/string/,
std/lang/hooks/string.velt; #2198), with these rules, and so is the cut of a byte range they
return pieces with (`byteSlice`, std/lang/string/byte_slice.velt, #2196; rt_abi.md "Which pieces
share"); the runtime keeps none of them.

### 12.3 JSON pull reader (`JSON.parse<T>`)

The reader is std's Velt code, with no runtime functions: `Reader`
(std/encoding/json/reader.velt), which the decoders the compiler generates per target type drive
over JSON text. JSON is strict RFC 8259 unless the options ask for JSONC; the first failure is
sticky.

### 12.4 JSON error messages

| Situation | Message |
|---|---|
| well-formed, but a different kind than the decoder asked for (incl. non-integral / out-of-range for `read_i64`), or no reader error at all (e.g. missing field) | `expected <expected> at <path>` — e.g. `expected string at $.name` (golden) |
| the text is not JSON (anywhere in it, also past the point where the decoder stopped; `JSON.parseValue` too) | Node 22's `JSON.parse` message, e.g. `Expected property name or '}' in JSON at position 1 (line 1 column 2)`, `Unexpected end of JSON input`, `Unexpected token 'x', "[x]" is not valid JSON` (positions, lines and columns in UTF-16 units) |
| syntax error the reader sees that V8 accepts (none is known) | `invalid JSON at <path>: <detail> (byte <offset>)`; for `parseValue` the path is that of the value being read when the error occurred (`$[1]`, `$.a`) |

The reader checks the whole text for a Node syntax error first (only on this failure path, so it
costs nothing on success), then gives the decoder's message. Over a driver's rows only the first
row and the unknown-key messages occur (a nested JSON cell's own failure is a mismatch at its
path).

With the reader's options: an unknown key (rejected) is `unknown field at <path>` (the decoder
puts the key in the path), and nesting past `max_depth` is
`JSON nested deeper than <max_depth> levels at <path> (byte <offset>)` (also from
`JSON.parseValue`). The prelude passes `max_depth` 128 unless the program sets
`maxDepth`.

`<detail>` is one of `unexpected end of input`, `unexpected character 'c'` (control characters as
`U+XXXX`), `expected ':'`, `expected ',' or '}'`, `expected ',' or ']'`, `expected string key`,
`invalid number`, `invalid escape`, `invalid \u escape`, `control character in string`,
`unexpected trailing characters`. `<offset>` is the byte offset in the source's UTF-8 (not a
string position: it locates the error in the input text as an editor or a byte-level tool sees
it; for ASCII input the two agree). Path syntax
(`$`, `$.a.b`, `$.tags[1]`) is the compiler's choice; the reader inserts it, shortened when it
has more than 20 segments (each starting at `.` or `[`) to the first and last 10 with `…`
between (`$[0][0]…[0].name`).

### 12.5 `json.Value` (`JSON.parseValue`)

A `JsonValue` is std's Velt code (std/prelude/json/json_value.velt: a tape, or a tree of nodes
built and edited in place, docs/internals/design/json-engine.md); it has no runtime functions.

### 12.6 Performance

The reader's speed is `bench/json/`'s.

## 13. Dev mode (`velt dev`, [hot-reload.md](../design/hot-reload.md))

Nothing here changes the ABI generated code uses; it is how std behaves under the `velt dev`
supervisor (whose side of the dev channel is crates/veltc/src/dev/handover), and how `velt` hosts
JIT-compiled programs.

### 13.1 Listener handover
`VELT_DEV_SOCKET` names the supervisor's dev channel: a Unix socket path, or on Windows a local
named pipe (`\\.\pipe\velt-dev-<pid>-<n>`, byte mode; a program retries for up to 5 s while every
pipe instance is busy). Each request is one connection. Only a program that `velt dev` builds to run has
the code for it (`velt_sema::CheckOptions::supervised`, behind `stdUsed("veltDev")`): one that such a program
starts has the variable too, and listens itself. When the variable is set, std's
`listen` (std/net/tcp_handed.velt, through `#dev-handover`: std/dev/handover_posix.velt,
handover_win32.velt, on the executor's blocking pool) connects, sends `listen <addr>\n` (the
address exactly as the program passed it) and receives the listening socket, or
`err <message>\n` (the operation then fails with that message and code 99, other):
- Unix: `ok\n` with the socket's descriptor attached (`SCM_RIGHTS`);
- Windows: `ok <hex>\n`, where `<hex>` is the `WSAPROTOCOL_INFOW` record (lowercase hex, two
  digits per byte) from `WSADuplicateSocketW` for the requesting process (the supervisor takes its
  id from the pipe, `GetNamedPipeClientProcessId`); the program opens its own descriptor of the
  same socket with `WSASocketW(FROM_PROTOCOL_INFO, …, WSA_FLAG_OVERLAPPED |
  WSA_FLAG_NO_HANDLE_INHERIT)`.

The supervisor
binds each address on its first request and returns the same socket to every later request and
program version, so connections queue in the kernel backlog across restarts and port 0 keeps
its port. A program with more than one listener open on an address asks for the others with
`listen#<n> <addr>\n` (`n` from 1, the lowest number none of its open listeners has:
std/net/fd_handed.velt), each a socket of its own: on port 0 each has its port, on a fixed port the second
fails as it would without the supervisor (the `(os error <n>)` of the message gives the error's code).
Listeners that share a fixed port (`reusePort`, not on Windows) are one socket, number 0. Nowhere else does a
program get two copies of one: on Windows, of two `accept` calls on copies the one that finds the
connection taken waits in the system call, though the socket is non-blocking. Versions don't overlap: the
one before has exited when the next one runs. After a restart the numbers
go by the order the listeners are opened in. Without the variable std binds the address itself.

### 13.2 Stopping
In dev mode (`VELT_DEV_SOCKET` set) std handles a stop request while a server that joined the
graceful stop (velt/dev's `joinStop`) has not reported itself drained (`drained`;
std/dev/stop.velt): such servers stop accepting (the supervisor still holds the socket), in-flight
requests get up to 1 s to finish, stdout is flushed and the process exits with status 0. The
runtime has no functions for it. While no server has joined, or once every one drained, the stop
request keeps its default (the program is terminated).

The stop request is:
- Unix: SIGTERM. Outside dev mode SIGTERM keeps its default action.
- Windows (no SIGTERM): when a server joins, the program opens a **stop channel**, a
  connection that sends `watch-stop\n` and gets `ok\n` (closed again once every server drained); the supervisor keeps it (by the client
  process id) and writes `stop\n` to ask for the stop. The supervisor closing the channel (it
  exited) also counts as a stop request. A program without a stop channel (no server joined) is
  terminated, like SIGTERM's default action. A Unix supervisor answers `watch-stop` with `err`.

The supervisor kills a program that has not exited 1.5 s after the stop request.

### 13.3 Build report (JIT host)
One more request on the same dev channel, sent by `velt dev --host` (not by programs): `built ok\n`
or `built failed <the host's process id>\n`, then one line per source file the build read (the hash of the text it read, or `-`
where it isn't known, a tab, the path), then an empty line. After `ok`
the host blocks until the supervisor answers `go\n` (sent once the previous version has stopped),
then runs the program. After `failed` it ends at once; the supervisor takes the process id from the
report where the system doesn't tell it any more, as macOS of a connection that is closed.

**Reload channel** (hot swap, [hot-reload.md](../design/hot-reload.md)): after `go` the host keeps
that connection open. For each later version the supervisor writes `reload\n`, one line
per file it saw change and an empty line; the host
builds the current sources while the program runs and answers `swapped <n>\n` (n functions
swapped into the running program), `restart <reason>\n` (the program must restart to run the
new version; nothing was changed) or `failed\n` (the build failed; the host printed the
diagnostics), each followed by one line per source file the build read and an empty line; after
`failed` comes one line more, the diagnostics as `check --json` lists them. A
closed channel means the other side has gone away.

On macOS and Linux `VELT_DEV_SUPERVISOR` gives a host the supervisor's process id. The host takes it
out of its environment before the program runs, and ends itself, with the program, once that process
is no longer its parent. On Windows the supervisor's job object ends its programs.

### 13.4 Hosting JIT code in `velt`
A JIT program calls no runtime function: `velt` holds no copy of the runtime. What it takes from
`velt` is in the symbol table veltc registers with `JITBuilder::symbol`
(`crates/veltc/src/dev/process_statics.rs` `symbol_table`): mimalloc's functions, which std's heap
hooks call and which is `velt`'s own global allocator, and the words of std's process statics (C, `crates/veltc/src/dev/host.c`).
Other symbols (`memcpy`, `fmod`, ...) resolve from the process.

On Windows x64 the JIT (`velt_codegen_cl::DevSession`) registers each loaded program's unwind
info with `RtlAddFunctionTable` (code and records in one arena), so stack walks get through JIT
frames as they do through linked code's `.pdata`.

### 13.5 The rule against cached code pointers
A hot swap reaches new calls through each function's trampoline; a future in flight keeps the
`poll`/`drop` of the version that created it (its `VeltFut` header). Rule: only vtables (via
relocations) and `VeltFut` headers may store code addresses. Runtime APIs that take callbacks
(timers, WebSockets, child processes, ...) keep them replaceable the same way. The one exception is
drop glue kept with a value in flight (a join's or a spawned task's result): it matches the values'
layout, which a swap doesn't change (a changed layout restarts the program), and old code is never
freed, so the pointer stays callable after a swap. A value's drop glue goes away with the value.

## 14. Standard library breadth

Runtime symbols behind the std modules of https://veltlang.com/docs/std/. Same conventions as above:
string arguments are borrowed `const VeltStr*`, `out` parameters receive owned values, handles are
`u64`s (§3.2). None of them store code pointers (§13.5): callbacks in these modules are compiled
Velt code, never function pointers kept by the runtime.

`VeltArray<T>` = `{ T* ptr; u64 len; u64 cap; }` (cap in elements; read as `i64`, 0 and negative
values are memory the array does not own, `rt_abi.md` "Array length limit"), the layout of a Velt `T[]`
of a Copy element type, built from a Rust `Vec<T>` (same allocator), like `VeltStrArray`.

### 14.1 Randomness and local time

**[non-additive, #2196]** The operating system's random numbers are std code (`#os-random`:
std/lang/random/os.velt over `getrandom` on Linux, `getentropy` on macOS and under WASI,
`BCryptGenRandom` with the system's preferred generator on Windows, the JS host's
`crypto.getRandomValues`). velt/crypto's `randomBytes` and `randomInt`, UUIDs and the seed of
`Math.random()` draw through it; a failing generator stops the program (a panic).
No runtime function is involved.

**[non-additive, #2196]** The local time zone's offset is std code (`#localtime`:
std/time/localtime_posix.velt over the C library's `localtime_r` and `tm_gmtoff`,
localtime_win32.velt over `TZ` when it names UTC or a fixed offset, else Win32's
`GetDynamicTimeZoneInformation` and `SystemTimeToTzSpecificLocalTimeEx`; UTC on WebAssembly):
no runtime function is involved.

### 14.2 Regular expressions (`velt/text`)

**[non-additive, #2196]** Regular expressions are std code
([the regular expression engine](../design/regex-engine.md), `std/text/regex/`): a pattern is
parsed, compiled and matched in Velt, on the subject's own bytes. No runtime function or
handle is involved. std's `replace` builds its
result with the string builder (§12.1) and std's `byteSlice`.

### 14.3 Child processes (`velt/process/child`)

No runtime function: child processes are std's own. `execSync` blocks its thread without the
executor: std/process/child/exec_sync_posix.velt on macOS and Linux (`posix_spawn`, a `poll`
loop on its pipes and `waitpid`), std/process/child/exec_sync_win32.velt on Windows
(`CreateProcessW` with named pipes whose parent ends are overlapped, one
`WaitForMultipleObjects` loop on their reads and the input's write, then the process handle's
wait); on WebAssembly it fails with `ENOTSUP`, as `spawn` and `exec` do. `spawn` and `exec` are
std's own on every native target
(std/process/child/child_sched.velt: `posix_spawn` with the exit and the pipes on the executor's
reactor on macOS and Linux, `CreateProcessW` with the exit wait and the pipes on its blocking
pool on Windows). Exit codes: the process's code (std reports `128 + signal` for a child killed
by a signal on macOS and Linux). Spawn failures are `IoResult` errors whose message starts with
`spawn <program>: `.

### 14.4 Standard input (`velt/process`)

Standard input is std code: one process-wide read-ahead buffer
(std/process/stdin_buffer.velt) over `#stdin-sys` (`read` on fd 0 on macOS, Linux and WASI;
`ReadConsoleW` or `ReadFile` on Windows; none under a JS host), locked with a `Mutex`'s lock
(std/lang/hooks/mutex.velt);
an async read is the sync one on the executor's blocking pool (std/process/rt_sched.velt), and
text is decoded lossily. Neither runtime has stdin functions.

### 14.5 Machine facts (`velt/os`)

No runtime functions: `velt/os`'s facts are std code over the C library and Win32
(`#os-sys`: std/os/sys_darwin.velt, sys_linux.velt, sys_win32.velt; on WebAssembly
sys_wasm.velt), and its architecture is the build's `x64` or `arm64` condition (`#os-arch`).

### 14.6 UDP and DNS (`velt/net/udp`, `velt/net/dns`)

No runtime functions: `velt/net/udp`'s sockets are non-blocking sockets on the reactor of the
executor in Velt on every native OS (std/net/udp/udp_sched.velt; Windows' through AFD), and
`velt/net/dns`'s lookups run `getaddrinfo` on its blocking pool
(std/net/dns/lookup_sched.velt). On WebAssembly, std's default variants (std/net/udp/rt.velt,
std/net/dns/rt.velt) fail with `ENOTSUP`.

### 14.7 File streams (`velt/fs`)

File streams are std code in a native build: std/fs/stream_sched.velt keeps every open reader and
writer in one table for the process (a reader's file, its range left and its metadata as of the
open; a writer's file and its 64 KiB buffer), and runs each open, read, write and close on the
executor's blocking pool, over the C library's file descriptors on macOS and Linux and Win32
handles on Windows (`#fs-stream-os`). A handle used after `close` fails with `EBADF`; a writer
released unclosed is flushed then (errors ignored). Lines and text are std code
(std/fs/line_buffer.velt): a reader's bytes read ahead, 64 KiB per read, split at `\n` by
`indexOfByte` and decoded there. No runtime has file stream functions: on WebAssembly every
open fails with `ENOTSUP` (std/fs/stream_none.velt).

### 14.8 TLS

The runtime has no TLS (#2392). The TLS 1.3 and 1.2 client and server are Velt code
(`std/net/tls/`), over the reactor's sockets (a listener `velt dev` hands over is adopted onto the
reactor; an OS without a reactor gets `ENOTSUP`): `connectTls`, `listenTls`, `startTls`, the HTTP server, the
`fetch` client and WebSockets. Clients trust Mozilla's root certificates (a std table generated
from Mozilla's list) plus optional extra PEM CAs; no system trust store is read.

### 14.9 WebSockets (`velt/net/websocket`)

`velt/net/websocket` is written in Velt (`std/net/websocket/`) on std/net streams (§6): a client
connects with `connect` / `connectTls` (§14.8), a server takes the connection a
request on the Velt HTTP server switched to (`HttpResponse.upgrade`). A `WebSocket` is a struct of
the `TcpStream` and a `shared` value holding the connection's send queue and reader (one lock), so
there is no `VeltWs` handle and no runtime symbol. It uses public APIs only (reads with
`TcpStream.read`, masking keys from `randomBytes`, text through `u8[]`'s `write` and `utf8Slice`),
except the process-wide registry of the topics, a static atomic (§2.2). A send encodes its frame
into the connection's queue at the call (call order is wire order, also before a server-side upgrade
completes) and completes once it is queued; a flusher task started by whoever queues into an idle
connection writes everything queued in one write (a reply by the connection's reading task, with no
more input waiting, is written at once instead), and a send waits while more than 1 MiB is queued.
No callbacks are stored (§13.5).

### 14.10 HTML escaping, databases and HTTP

These have no runtime functions. `escapeHtml` and std/jsx's escaping are Velt code
(`std/text/html.velt`). The SQLite, Redis and PostgreSQL clients are packages of
[velt-lang/db](https://github.com/velt-lang/db): `velt/db/sqlite` (which calls SQLite through `declare c`,
[c-ffi.md](../design/c-ffi.md)), `velt/db/redis` (plain Velt on `velt/net`) and `velt/db/postgres` (plain Velt on
`velt/net` and its TLS client). The HTTP server
and client are Velt code (§7).

### 14.11 Fast random numbers

`Math.random()` and `velt/random` are Velt code (`std/lang/random/wyrand.velt`), seeded from the
operating system's random numbers (§14.1): under WASI wasi-libc's `getentropy`
([wasi-libc.md](../design/wasi-libc.md)), under a JS host the glue's `velt:random`.`fill`
(`crypto.getRandomValues`). No runtime function is involved on any target. Not for secrets.
