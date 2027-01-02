// JS glue for Velt programs of several threads in WebAssembly (`--target
// wasm32-unknown-unknown-threads`, unstable; docs/internals/design/wasm-threads.md), over
// velt_web.mjs, which every browser module has beside it.
//
// The whole program runs in workers: the page's thread makes them, prints and hears the end, and
// runs no Velt code, so it never waits. Worker 0 runs `main` in turns of its own event loop
// (velt_web.mjs), so host functions, promises and an OffscreenCanvas belong to it. The executor's
// other threads each get a worker with an instance of its own of the same module over the same
// memory, where they sleep when they have nothing to do. A start of one (`velt:threads.begin`) is a
// message to the page's thread, which hands it to a worker it has ready.
//
// Browser:  import { runVelt } from "./velt_threads.mjs";
//           const code = await runVelt(fetch("app.wasm"), {
//             workers: 4,                         // the machine's cores by default
//             host: new URL("./host.mjs", import.meta.url),  // its default export, called on
//             data: { canvas }, transfer: [canvas],          // worker 0 with `data`, gives the
//           });                                              // host functions by import module
//           // Its second argument is a promise of the program, as `loadVelt` gives it, before `main`.
// Node:     node velt_threads.mjs app.wasm
//
// Sharing memory needs a page that is cross-origin isolated (the headers
// `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`). On
// any other page the program runs all the same, in worker 0 alone: `workerCount()` is 1 there, and
// the console says why. So it is in a browser without `Atomics.waitAsync`.

import { VeltExit, clockHost, defaultWrite, endNode, envHost, loadVelt } from "./velt_web.mjs";

const node = globalThis.process?.getBuiltinModule;
const threads = node?.("node:worker_threads");
const URL_HERE = import.meta.url;
/** How a message that starts a worker is told from any other. */
const TAG = "velt-thread";
/**
 * The end of a thread's stack that the program's own functions stop above (velt_codegen_llvm
 * `llc/stack_guard.rs`): for the code of the C library and of velt_support, which has no such check.
 */
const STACK_SPARE = 16384;
/** The most workers a program is given. */
const MOST_WORKERS = 256;

/**
 * Run a Velt program of several threads.
 * @param {BufferSource | WebAssembly.Module | Response | Promise<Response>} source
 * @param {{ workers?: number, write?: (stream: number, bytes: Uint8Array) => void,
 *           host?: URL | string, data?: unknown, transfer?: Transferable[],
 *           env?: Record<string, string> }} options `env`: the program's variables at its start; `host`:
 *        a module of the program's host functions. An `await` at its top can end node 22 with a fault
 *        of node's own where the run ends while it loads: wait in the function it exports instead.
 * @returns {Promise<number>} the exit code, as velt_web.mjs's `runVelt`
 */
export async function runVelt(source, options = {}) {
  const wanted = options.workers ?? cores();
  if (!Number.isInteger(wanted) || wanted < 1 || wanted > MOST_WORKERS) {
    throw new RangeError(`velt: workers is ${wanted}, not a whole number from 1 to ${MOST_WORKERS}`);
  }
  const module = await compile(await source);
  const missing = wanted > 1 ? lacks() : undefined;
  if (missing) console.warn(`velt: the program runs on one thread: ${missing}`);
  const shares = lacks() === undefined;
  const count = shares ? wanted : 1;
  const memory = shares ? sharedMemory() : null;
  // One clock for all: each worker's `performance.now()` counts from its own start.
  // A line can end on a different worker from the one that began it. The
  // page owns the console and sees the buffered writes before it ends.
  // Node's workers write straight to their file descriptors as before.
  const consoleOut = threads || options.write ? undefined : defaultWrite();
  const common = { tag: TAG, module, memory, count, origin: performance.timeOrigin, env: options.env };
  // The writes every worker sent so far: messages of two workers may come in either order, and the
  // end, which one of them tells, must not overtake what another printed before it.
  if (shares) common.sent = new Int32Array(new SharedArrayBuffer(4));
  // Each worker's marks, 64 numbers: how many, then they.
  if (shares && options.marks) common.marks = new Int32Array(new SharedArrayBuffer(4 * 64 * 64));
  const heard = [];
  let printed = 0;
  let ending;
  let told = false;
  let over = false;
  const ready = [];
  const all = [];
  return new Promise((resolve, reject) => {
    // Every end comes here, once: the program's, a failed worker's, an error of the page's own
    // `write` or of a start that never came about. No worker outlives it, and what one sent before
    // it was stopped is not looked at.
    const end = (code, error, writes = 0) => {
      if (over) return;
      if (printed < writes) {
        ending = () => end(code, error, writes);
        return;
      }
      over = true;
      if (common.marks) options.marks(common.marks, [...heard, `end ${code} ${error} printed ${printed} of ${writes}`]);
      const stopped = all.map((w) => w.terminate());
      try {
        consoleOut?.finish();
      } catch (e) {
        error ??= e;
      }
      const settle = () => (error === undefined ? resolve(code) : reject(error));
      // A `process.exit` right after this one, while node still stops the workers, ended a run in some
      // thousands with a fault of node's own in place of the program's code (22.24 on Windows).
      if (threads) Promise.all(stopped).then(settle, settle);
      else settle();
    };
    const orFails = (f) => (value) => {
      if (over) return;
      try {
        f(value);
      } catch (error) {
        end(0, error ?? new Error("velt: the program could not go on"));
      }
    };
    const make = (first) => {
      const lane = all.length * 64;
      const w = newWorker(orFails((message) => {
        if (message.write) heard.push(`${lane / 64}: stream ${message.write}, ${message.bytes.length} bytes`);
        if (message.end) heard.push(`${lane / 64}: end`);
        if (message.write) {
          printed++;
          if (consoleOut) consoleOut(message.write, message.bytes);
          else options.write(message.write, message.bytes);
          ending?.();
        }
        else if (message.beforeTrap) consoleOut?.finish();
        else if (message.begin) (ready.pop() ?? make({ prints })).postMessage(message);
        else if (message.end) {
          told = true;
          end(message.code, message.error && unpacked(message.error), message.writes);
        }
        else if (message.loaded) spare();
      }), (error) => end(0, error), (code) => {
        // The end one told may still wait for what was printed before it.
        if (!told) end(0, new Error(`velt: a worker ended, with exit code ${code}, before the program did`));
      });
      all.push(w);
      w.postMessage({ ...common, ...first, lane }, first.transfer ?? []);
      return w;
    };
    // The other workers and the executor's monitor, while `main` already runs. Not before worker 0
    // has its instance: the first one lays out the memory.
    const prints = consoleOut !== undefined || options.write !== undefined;
    const spare = () => {
      for (let i = 0; i < count && count > 1; i++) ready.push(make({ prints }));
    };
    orFails(make)({
      main: true,
      host: options.host && String(options.host),
      data: options.data,
      transfer: options.transfer,
      prints,
    });
  });
}

/** What several threads need that is not here, if anything. */
function lacks() {
  if (threads === undefined && globalThis.crossOriginIsolated !== true) {
    return "the page is not cross-origin isolated (Cross-Origin-Opener-Policy: same-origin, Cross-Origin-Embedder-Policy: require-corp)";
  }
  // Worker 0 sleeps with it, in its event loop.
  if (typeof Atomics.waitAsync !== "function") return "this browser has no Atomics.waitAsync";
}

function cores() {
  return Math.min(threads ? node("node:os").availableParallelism() : (navigator.hardwareConcurrency ?? 1), 16);
}

async function compile(source) {
  if (source instanceof WebAssembly.Module) return source;
  if (typeof Response !== "undefined" && source instanceof Response) source = await source.arrayBuffer();
  return WebAssembly.compile(source);
}

/**
 * The memory a module of several threads imports: its first and its most pages are the linker's
 * (velt_link `wasm.rs`, `THREAD_ARGS`). A smaller maximum where the engine refuses to reserve that.
 */
function sharedMemory() {
  const [initial, maximum] = [MEMORY_PAGES, 32768];
  for (let most = maximum; ; most >>= 1) {
    try {
      return new WebAssembly.Memory({ initial, maximum: Math.max(most, initial), shared: true });
    } catch (e) {
      if (most <= initial) throw e;
    }
  }
}

/**
 * A worker running this file; `heard` gets its messages, `failed` its error, and `gone` the exit code
 * of one that ended (node's; a browser tells nobody of a worker that closes itself).
 */
function newWorker(heard, failed, gone) {
  if (threads) {
    const w = new threads.Worker(new URL(URL_HERE));
    w.on("message", heard);
    w.on("error", (error) => failed(error ?? new Error("velt: a worker failed")));
    w.on("exit", gone);
    return w;
  }
  const w = new Worker(URL_HERE, { type: "module" });
  w.onmessage = (e) => heard(e.data);
  w.onerror = (e) => failed(new Error(`velt: a worker failed: ${e.message ?? "it did not load"}`));
  return w;
}

/** Prints a worker's output: node's standard streams, a page's console by the line. */
function printer() {
  const fs = node?.("node:fs");
  return (stream, bytes) => fs.writeSync(stream, bytes);
}

/**
 * A thread's own note of the memory's size. `seen(end)` has it reach `end`: an engine may tell a thread
 * late, or never, that another one grew the memory, but a growth by nothing gives it the size
 * (velt_codegen_llvm `function/growth.rs`, which looks for the program itself). An end past that is a wrong
 * address or length.
 */
function noteOf(memory) {
  const behind = () => {
    throw new Error("velt: this browser does not tell a thread that another one added memory");
  };
  const seen = (end) => {
    if (memory.buffer.byteLength >= end) return;
    const has = memory.grow(0) * 65536;
    if (has < end) throw new RangeError(`velt: bytes up to ${end} are asked for, of a memory of ${has}`);
    for (let i = 0; memory.buffer.byteLength < end; i++) {
      if (i === 10000) behind();
      Atomics.wait(new Int32Array(memory.buffer), 0, 0, 1);
      memory.grow(0);
    }
  };
  return { behind, seen };
}

/**
 * A thread's own values (velt_codegen_llvm `function/tls.rs`): `begins(at)` copies their `size` bytes at a
 * thread's start, which lie behind their count, to the thread's block at `at`.
 */
function valuesOf(rt, memory, seen) {
  const { velt_tls_base, velt_tls_start } = rt.exports;
  const start = velt_tls_start.value;
  const size = new DataView(memory.buffer).getUint32(start, true);
  const begins = (at) => {
    seen(at + size);
    new Uint8Array(memory.buffer).copyWithin(at, start + 8, start + 8 + size);
    velt_tls_base.value = at;
  };
  return { size, begins };
}

/** The pages of memory a program of several threads starts with (velt_link `wasm.rs`, `THREAD_ARGS`). */
export const MEMORY_PAGES = 512;

/**
 * Opens a program of several threads in this worker, whose own page made it: a page that gives its workers
 * their work itself calls the program's exports (`@export`) from each. `velt:threads` is not there for it,
 * so the program starts no threads of its own: `workerCount()` is 1.
 *
 * One worker opens it with `first` and runs the modules' starts and `main`, before any other opens it.
 * Every other one gets a stack and thread-local values of its own, in memory added for it that stays.
 *
 * Page:    const memory = new WebAssembly.Memory({ initial: MEMORY_PAGES, maximum: 4096, shared: true });
 * Workers: const { exports } = await openVelt(module, { memory, first: lane === 0 });
 *          exports.work(phase, lane);
 * @param {BufferSource | WebAssembly.Module | Response | Promise<Response>} source
 * @param {{ memory: WebAssembly.Memory, first?: boolean, stack?: number,
 *           write?: (stream: number, bytes: Uint8Array) => void,
 *           imports?: Record<string, Record<string, Function>> }} options `stack`: the bytes of this
 *        thread's stack, 1 MiB unless given; the first thread's is the program's own, 8 MiB.
 * @returns the program as `loadVelt` gives it. A call that panics throws a `VeltExit`, one too deep for its
 *          stack a `WebAssembly.RuntimeError`; the worker may call again after either.
 */
export async function openVelt(source, { memory, first = false, stack = 1 << 20, write, imports }) {
  const { behind, seen } = noteOf(memory);
  const module = await compile(await source);
  const alone = { count: () => 1, stack: () => rt.exports.velt_stack_low.value, begin() {}, idle() {} };
  const provided = { "velt:threads": alone, ...imports };
  const rt = await loadVelt(module, {
    memory,
    seen,
    behind,
    write,
    imports: provided,
    trapped() {
      const { __stack_pointer: at, velt_stack_low: low } = rt.exports;
      return at.value < low.value ? "the stack ran out: calls too deep, or locals too large" : undefined;
    },
  });
  const { velt_tls_first, velt_stack_low, __stack_pointer } = rt.exports;
  const { size, begins } = valuesOf(rt, memory, seen);
  if (first) {
    begins(velt_tls_first.value);
    velt_stack_low.value = STACK_SPARE;
    rt.enter(() => rt.exports.velt_start());
    return rt;
  }
  const bytes = Math.max(stack, 2 * STACK_SPARE) + size;
  const low = memory.grow(Math.ceil(bytes / 65536)) * 65536;
  const at = (low + bytes - size) & -16;
  begins(at);
  rt.stackTop = __stack_pointer.value = at;
  velt_stack_low.value = low + STACK_SPARE;
  return rt;
}

// ---- In a worker ----

/** `velt:threads` and what else of a program of several threads differs from one of one. */
async function workerMain(message, post, begun) {
  const { module, main, count, origin } = message;
  const memory = message.memory ?? sharedMemory();
  const { behind, seen } = noteOf(memory);
  let rt;
  // Worker 0's wait in its event loop: one `waitAsync` at a time on its reactor's word, which any
  // thread's wake notifies; a wait a timer or a promise ended stays for the next.
  let wanted = 0;
  let armed = false;
  const channel = new MessageChannel();
  const turn = () => {
    armed = false;
    enter(() => rt.exports.velt_turn());
  };
  channel.port1.onmessage = turn;
  channel.port1.unref?.();
  const arm = () => {
    // The only thread is woken by its timers and its promises alone.
    if (wanted === 0 || armed || rt.ended || count === 1) return;
    armed = true;
    seen(wanted + 4);
    const wait = Atomics.waitAsync(new Int32Array(memory.buffer), wanted >> 2, 0);
    wanted = 0;
    if (wait.async) wait.value.then(turn);
    else channel.port2.postMessage(0);
  };
  const enter = (f) => {
    rt.enter(f);
    arm();
  };
  const threadsHost = {
    count: () => count,
    stack: () => rt.exports.velt_stack_low.value,
    begin: (start, arg, stack, size) => post({ begin: { start, arg, stack, size } }),
    idle(word) {
      wanted = word;
      // A turn `velt_web.mjs` runs (a timer's, a promise's) arms the wait once it returned.
      queueMicrotask(arm);
    },
  };
  const write = message.prints
    ? (stream, bytes) => {
        if (message.sent) Atomics.add(message.sent, 0, 1);
        post({ write: stream, bytes });
      }
    : threads
      ? printer()
      : undefined;
  const env = envHost();
  for (const [name, value] of Object.entries(message.env ?? {})) env.set(name, value);
  const clock = clockHost();
  const since = performance.timeOrigin - origin;
  const provided = {
    "velt:threads": threadsHost,
    "velt:clock": { now: () => since + clock.now(), date: clock.date },
    "velt:env": env,
  };
  let started;
  const running = new Promise((resolve) => (started = resolve));
  if (main && message.host) {
    const { default: host } = await import(message.host);
    Object.assign(provided, typeof host === "function" ? await host(message.data ?? {}, running) : host);
  }
  const say = write ?? ((_, bytes) => console.error(new TextDecoder().decode(bytes).trimEnd()));
  const imports = main ? provided : onWorkerZero(module, provided, say);
  rt = await loadVelt(module, {
    marks: message.marks,
    lane: message.lane,
    memory,
    seen,
    behind,
    write,
    imports,
    beforeTrap: threads ? undefined : () => post({ beforeTrap: true }),
    trapped() {
      const { __stack_pointer: at, velt_stack_low: low } = rt.exports;
      return at.value < low.value ? "the stack ran out: calls too deep, or locals too large" : undefined;
    },
    ended: (code, error) =>
      post({ end: true, code, error: error === undefined ? error : packed(error), writes: message.sent && Atomics.load(message.sent, 0) }),
  });
  const { velt_tls_first, velt_stack_low } = rt.exports;
  const { __stack_pointer, __indirect_function_table } = rt.exports;
  const { size, begins } = valuesOf(rt, memory, seen);
  if (main) {
    begins(velt_tls_first.value);
    // A leaf may write 128 bytes below the pointer without moving it. Even at
    // address zero leave room for that, so the guard trips before the write.
    velt_stack_low.value = STACK_SPARE;
    post({ loaded: true });
    // What the host's module does with the program comes before `main`.
    started(rt);
    await running;
    return enter(() => rt.exports.velt_start());
  }
  const begin = await begun;
  // What the thread is handed may be in memory added while this worker started.
  if (message.memory) memory.grow(0);
  // The values at the top of the thread's memory, its stack below them.
  const at = (begin.stack + begin.size - size) & -16;
  begins(at);
  rt.stackTop = at;
  __stack_pointer.value = at;
  velt_stack_low.value = begin.stack + STACK_SPARE;
  rt.enter(() => __indirect_function_table.get(begin.start)(begin.arg));
}

/**
 * The host functions of a thread that isn't worker 0's: the embedder's, and std's that hold a JS
 * value or a promise, belong to worker 0, whose values and event loop they are. A call of one
 * here stops the program and says so.
 */
function onWorkerZero(module, provided, write) {
  const out = { ...provided };
  for (const { module: name, name: f } of WebAssembly.Module.imports(module)) {
    if (["env", "velt:out", "velt:turns", "velt:random"].includes(name) || provided[name]) continue;
    (out[name] ??= {})[f] = () => {
      const text = `panic: host function ${name}.${f} is called off worker 0, which alone may call the host's functions: give its task to worker 0, spawn(task, { worker: 0 })\n`;
      write(2, new TextEncoder().encode(text));
      throw new VeltExit(101);
    };
  }
  return out;
}

// ---- Errors between threads ----

// A message carries an error's name only where it is one of JavaScript's own, and none of its fields.

/** Those of an error that aren't enumerable, as `new` makes it; the last is an `AggregateError`'s. */
const HIDDEN = ["name", "message", "stack", "cause", "errors"];
const KINDS = { AggregateError, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError };

/** What a message can carry of a thrown `value`, for `unpacked`; `what` starts the text of one it can't. */
function packed(value, what = "") {
  return carried(value, new Set()) ?? asText(value, what);
}

function asText(value, what = "") {
  let text = "a value that has no text was thrown";
  try {
    text = String(value);
  } catch {}
  return carried(new Error(`velt: ${what}${text}`), new Set());
}

/** A field that can't be sent is left out, as is an error's way back to one it is in. */
function carried(value, within) {
  try {
    const plain = !(value instanceof Error) || (typeof DOMException === "function" && value instanceof DOMException);
    if (plain) return { value: structuredClone(value) };
    if (within.has(value)) return;
    within.add(value);
    const kind = Object.keys(KINDS).find((name) => value instanceof KINDS[name]);
    const fields = [];
    for (const key of new Set([...HIDDEN, ...Object.keys(value)])) {
      let field;
      try {
        field = value[key];
      } catch {
        continue;
      }
      if (field === undefined && !Object.hasOwn(value, key)) continue;
      const errors = key === "errors" && kind === "AggregateError" && Array.isArray(field);
      const sent = errors ? { list: field.map((e) => carried(e, within) ?? asText(e)) } : carried(field, within);
      if (sent) fields.push([key, sent]);
    }
    within.delete(value);
    return { kind: kind ?? "Error", fields };
  } catch {
    // It can't be cloned.
  }
}

function unpacked({ value, list, kind, fields }) {
  if (list) return list.map(unpacked);
  if (!fields) return value;
  const error = new (KINDS[kind] ?? Error)([]);
  for (const [key, field] of fields) {
    const enumerable = !HIDDEN.includes(key) || (key === "errors" && kind !== "AggregateError");
    Object.defineProperty(error, key, { value: unpacked(field), enumerable, writable: true, configurable: true });
  }
  return error;
}

/** A worker's first message says what it is; a later one, which may come while it loads, starts its thread. */
function listen(on, post) {
  let begun;
  const begin = new Promise((resolve) => (begun = resolve));
  on((message) => {
    if (message?.begin) begun(message.begin);
    else if (message?.tag === TAG) {
      workerMain(message, post, begin).catch((reason) => {
        const M = message.marks;
        if (M) M[message.lane + ++M[message.lane]] = 1500;
        // Never without an error, which would be a program that ended well.
        const error = reason ?? new Error("velt: the program could not start: its host was rejected without a reason");
        post({ end: true, code: 0, error: packed(error, "the program could not start: ") });
      });
    }
  });
}

if (threads && !threads.isMainThread) {
  const port = threads.parentPort;
  listen((f) => port.on("message", f), (m) => port.postMessage(m));
} else if (typeof WorkerGlobalScope !== "undefined" && globalThis instanceof WorkerGlobalScope) {
  listen((f) => addEventListener("message", (e) => f(e.data)), (m) => postMessage(m));
} else if (threads && process.argv[1] && URL_HERE === node("node:url").pathToFileURL(process.argv[1]).href) {
  const file = process.argv[2];
  const workers = Number(process.env.VELT_THREADS) || undefined;
  // What std reads for itself; a JS host passes no other variables (velt_web.mjs `envHost`).
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.startsWith("VELT_")));
  endNode(runVelt(node("node:fs").readFileSync(file), { workers, env }));
}
