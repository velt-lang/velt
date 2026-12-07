# Runtime C ABI, part 2: async, std/fs, std/net, process, shared state, strings & JSON

Implemented in `crates/velt_rt` (native targets) and `crates/velt_rt_wasm` (WebAssembly), tested
from Rust with hand-written state machines in `crates/velt_rt/tests/abi/` and from C in
`crates/velt_rt/tests/link_check.rs`. It changes only through a reviewed contract change.
Everything from [rt_abi.md](rt_abi.md) holds (`bool` is `u8`, `VeltStr` = static / inline /
counted heap string, see rt_abi.md "Strings"). All functions are `#[no_mangle]`, `extern "C"` or
`extern "C-unwind"` (§1.5); VIR signatures are scalar/pointer only. Every `velt_rt_*` name in a
table of this file is exported by velt_rt and listed in the JIT host's symbol table
(`crates/velt_rt_host/tests/abi_symbols.rs` checks it); a symbol only velt_rt_wasm defines is
named in prose.

Semantics follow https://veltlang.com/docs/reference/async/: a stored promise **starts when it
is created** (`velt_rt_fut_start`, §1.1) and runs as a local promise of the task that created it;
directly awaited calls are embedded state machines.

**Which executor runs the tasks.** On a native target the executor is written in Velt
(std/lang/hooks/sched*.velt): lowering calls its hooks in place of the task and promise
functions of §1 and §2 (velt_vir `lower/sched.rs`; the externs std declares are listed in
velt_common `std_hooks::SCHED_EXTERNS`), and the hooks keep the semantics this file states. The
executor's workers use the runtime's leaves (§5, §6, §14) through the C waker of §1. On native
targets velt_rt has none of the promise functions: a promise shared outside any task (a C
library's thread, the program's thread before the executor started) and every share in a program
without the executor go to std's off-task hub (std/lang/hooks/share_off.velt, #3782, #2196 J).
Both WebAssembly targets run on the executor in Velt, on their one thread, as a native program
does (#3905): `wasm32-wasip1` from `velt_main` to its end, `wasm32-unknown-unknown` (a JS host) in
the turns the host drives (§2.5). velt_rt_wasm has no executor and no async function: std's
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

  The Rust executors pass a header (on the stack, beside the `VeltCx`) with the runtime's own
  table and their `&mut Context`; runtime leaves recognize the table and use that `Context`
  as it is (velt_rt `task/waker.rs`). A `clone` through that table returns a boxed header
  owning a Rust `Waker`. For any other table a leaf's Rust waker is `RawWaker::new(header,
  &FORWARD)`, whose entries call the header's table: nothing is allocated on a clone.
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
  with `velt_rt_microtask`): once the child or heap future is READY, the code after the `await`
  runs one microtask later, as in Node. `if (*cx->await_word != 0) { t = velt_rt_await_tick(cx); if
  (t != 0) { st->ticket = t; suspend; on resume: if (!velt_rt_await_ready(st->ticket, cx))
  return 0; } }`. An inline `await Promise.all([…])` takes two such steps once it settles (Node
  settles the joined promise in the reaction it queues on the deciding input, and the `await`'s
  step follows). The result stays where it is (child state offset 0, or moved out of the heap
  future before it was freed) and is dropped by the cancel path of that suspension. The word is
  0 while no other job of the task could run first (its microtask queue is empty and no
  synchronous run is under way: a started promise's first run, a promise run from inside another
  poll, the evaluation of an inline `Promise.all`'s elements when one is a call of the program's
  async function, which raises the word itself and lowers it on every way out: velt_vir
  async_fn/all.rs), so `await`-only code pays one load and branch. A program that calls none of
  `velt_rt_fut_start`, `velt_rt_microtask`, `velt_rt_latch_open`, `velt_rt_fut_detach`,
  `velt_rt_race`, `velt_rt_race_ok`, `velt_rt_all_or_reject` and has no inline `Promise.all` in
  its own (not std's) code can never make the word non-0;
  lowering drops its checks (velt_vir `async_fn/await_order.rs`). One whose only way is an inline
  `Promise.all` keeps them, except in the entry's poll when only `velt_main` refers to it: a
  join's raise ends inside the poll that made it (it raises the word from a child's first poll on
  and lowers it before an element that awaits), and the root's poll never runs inside another
  poll of its task. One with an `await` in an element after the first counts as an observer for
  the entry too: that `await`, the entry's own, takes its step behind those of the children
  started before it, which its resume polls first.
- Every runtime function returning `VeltFut*` allocates exactly that object and does no work until
  the first poll, except that a timer's deadline is fixed at creation (like Rust's `sleep`).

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

`cargo test -p velt_rt --release --lib text_perf -- --nocapture` prints the builder's time for
1M `push_str` + 1M `push_byte` into one string. The reader's speed is `bench/json/`'s.

## 13. Dev mode (`velt dev`, [hot-reload.md](../design/hot-reload.md))

Nothing here changes the ABI generated code uses; it is how std behaves under the `velt dev`
supervisor (whose side of the dev channel is crates/veltc/src/dev/handover), and how `velt` hosts
JIT-compiled programs.

### 13.1 Listener handover
`VELT_DEV_SOCKET` names the supervisor's dev channel: a Unix socket path, or on Windows a local
named pipe (`\\.\pipe\velt-dev-<pid>-<n>`, byte mode; a program retries for up to 5 s while every
pipe instance is busy). Each request is one connection. When the variable is set, std's
`listen` (std/net/tcp_sched.velt, through `#dev-handover`: std/dev/handover_posix.velt,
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
its port. Without the variable std binds the address itself.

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
or `built failed\n`, then one line per source file the build read, then an empty line. After `ok`
the host blocks until the supervisor answers `go\n` (sent once the previous version has stopped),
then runs the program.

**Reload channel** (hot swap, [hot-reload.md](../design/hot-reload.md)): after `go` the host keeps
that connection open. For each later version the supervisor writes `reload\n`; the host
builds the current sources while the program runs and answers `swapped <n>\n` (n functions
swapped into the running program), `restart <reason>\n` (the program must restart to run the
new version; nothing was changed) or `failed\n` (the build failed; the host printed the
diagnostics), each followed by one line per source file the build read and an empty line. A
closed channel means the other side has gone away.

### 13.4 Hosting JIT code in `velt` (`velt_rt_host`)
`crates/velt_rt_host` compiles `crates/velt_rt/src` a second time as an rlib for `velt`, with
`cfg(velt_rt_host)` removing the C `main` (a Cargo *feature* would not do: features unify across a
workspace build and would strip `main` from the staticlib every program links). Its
`[dependencies]` and `[features]` must equal `velt_rt`'s (`crates/velt_rt_host/tests/manifest.rs`).
It exposes:
- `abi_symbols::ABI_SYMBOLS: [(&str, AbiAddress); N]`, generated by `crates/velt_rt/build.rs` from
  every `#[no_mangle] extern "C"` or `extern "C-unwind"` function in the sources (except `main`);
  the JIT registers it with `JITBuilder::symbol`. A test checks it contains every `velt_rt_*` name
  in the tables of rt_abi.md and this file. Other symbols (`memcpy`, `fmod`, ...) resolve from the
  process.
- `entry::run_main(velt_main)`: what `main` does (runtime init, call, flush stdout) → exit code.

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
`velt_rt_random_bytes` and `velt_rt_random_u64` no longer exist.

**[non-additive, #2196]** The local time zone's offset is std code (`#localtime`:
std/time/localtime_posix.velt over the C library's `localtime_r` and `tm_gmtoff`,
localtime_win32.velt over `TZ` when it names UTC or a fixed offset, else Win32's
`GetDynamicTimeZoneInformation` and `SystemTimeToTzSpecificLocalTimeEx`; UTC on WebAssembly):
`velt_rt_local_offset_minutes` no longer exists in either runtime.

### 14.2 Regular expressions (`velt/text`)

**[non-additive, #2196]** Regular expressions are std code
([the regular expression engine](../design/regex-engine.md), `std/text/regex/`): a pattern is
parsed, compiled and matched in Velt, on the subject's own bytes. The twelve `velt_rt_regex_*`
functions and the `VeltRegex` handle no longer exist in either runtime. std's `replace` builds its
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
(`#thread-lock`: std's on a native target, `velt_rt_mutex_lock` elsewhere);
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
`indexOfByte` and decoded there. velt_rt has no file stream functions, and neither has
velt_rt_wasm: on WebAssembly every open fails with `ENOTSUP` (std/fs/stream_none.velt).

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
there is no `VeltWs` handle and no `velt_rt_ws_*` symbol. It uses public APIs only (reads with
`TcpStream.read`, masking keys from `randomBytes`, text through `u8[]`'s `write` and `utf8Slice`),
except the process-wide registry of the topics, a static atomic (§2.2). A send encodes its frame
into the connection's queue at the call (call order is wire order, also before a server-side upgrade
completes) and completes once it is queued; a flusher task started by whoever queues into an idle
connection writes everything queued in one write (a reply by the connection's reading task, with no
more input waiting, is written at once instead), and a send waits while more than 1 MiB is queued.
No callbacks are stored (§13.5).

### 14.10 HTML escaping, databases and HTTP

These have no runtime functions. `escapeHtml` and std/jsx's escaping are Velt code
(`std/text/html.velt`). The SQLite, Redis and PostgreSQL clients are packages: `sqlite`
(`packages/sqlite`, which calls SQLite through `declare c`,
[c-ffi.md](../design/c-ffi.md)), `redis` (`packages/redis`, plain Velt on `velt/net`) and
`postgres` (`packages/postgres`, plain Velt on `velt/net` and its TLS client). The HTTP server
and client are Velt code (§7).

### 14.11 Fast random numbers

`Math.random()` and `velt/random` are Velt code (`std/lang/random/wyrand.velt`), seeded from the
operating system's random numbers (§14.1): under WASI wasi-libc's `getentropy`
([wasi-libc.md](../design/wasi-libc.md)), under a JS host the glue's `velt:random`.`fill`
(`crypto.getRandomValues`). No runtime function is involved on any target. Not for secrets.
