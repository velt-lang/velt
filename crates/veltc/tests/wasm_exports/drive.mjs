// node drive.mjs <directory with app.wasm and the glue> <one | threads>
import { Worker, isMainThread, workerData, parentPort } from "node:worker_threads";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const [dir, how] = isMainThread ? process.argv.slice(2) : workerData.args;
const glue = (name) => import(pathToFileURL(join(dir, name)).href);
const write = (_, bytes) => process.stdout.write(bytes);
const LANES = 4;

/** What a call of `f` ends with. */
function end(f) {
  try {
    return f();
  } catch (e) {
    return e.code ?? e.constructor.name;
  }
}

/**
 * What `deep` gives after calls that left the program's stack where they threw: 20,000 panics, and calls
 * that run out of stack (which the engine's own stack may do first, with an error of its own).
 */
function again({ boom, deep }) {
  const ends = new Set();
  for (let i = 0; i < 20000; i++) ends.add(end(boom));
  const first = end(() => deep(2000));
  let over = 0;
  for (let i = 0; i < 3; i++) over += /^R(untime|ange)Error$/.test(end(() => deep(100000000)));
  return `after ${[...ends].join()} ${first} ${over} ${end(() => deep(2000))}`;
}

/** What one call of each export gives. */
function each(exports) {
  const { mixed, deep, boom, flag } = exports;
  let ended = "no end";
  try {
    boom();
  } catch (e) {
    ended = `${e.constructor.name} ${e.code}`;
  }
  return `mixed ${mixed(0.5, 0.25, 7, 1, 3)} deep ${deep(2000)} boom ${ended} flags ${[0, 1, 2, 256].map(flag)}`;
}

if (!isMainThread) {
  const { module, memory, lane, gate } = workerData;
  const { openVelt } = await glue("velt_threads.mjs");
  const { exports } = await openVelt(module, { memory, first: lane === 0, stack: 1 << 20, write: () => {} });
  parentPort.once("message", () => {
    let sum = 0;
    for (let phase = 1; phase <= 500; phase++) {
      sum += exports.work(phase, lane);
      // All lanes are done with a phase before one begins the next. (The notify of the phase before may come
      // late and wake one that waits in this: it waits on.)
      const turn = Atomics.load(gate, 1);
      if (Atomics.add(gate, 0, 1) === LANES - 1) {
        Atomics.store(gate, 0, 0);
        Atomics.add(gate, 1, 1);
        Atomics.notify(gate, 1);
      } else while (Atomics.load(gate, 1) === turn) Atomics.wait(gate, 1, turn);
    }
    parentPort.postMessage(`lane ${lane} ${sum} of ${exports.total()} starts ${exports.starts()} ${each(exports)} ${again(exports)}`);
  });
  parentPort.postMessage("open");
} else if (how === "threads") {
  const { MEMORY_PAGES } = await glue("velt_threads.mjs");
  const module = await WebAssembly.compile(readFileSync(join(dir, "app.wasm")));
  const memory = new WebAssembly.Memory({ initial: MEMORY_PAGES, maximum: 4096, shared: true });
  const gate = new Int32Array(new SharedArrayBuffer(8));
  const heard = (w) => new Promise((resolve, reject) => w.once("message", resolve).once("error", reject));
  const all = [];
  for (let lane = 0; lane < LANES; lane++) {
    const w = new Worker(new URL(import.meta.url), { workerData: { args: [dir, how], module, memory, lane, gate } });
    all.push(w);
    await heard(w);
  }
  const said = all.map(heard);
  for (const w of all) w.postMessage("go");
  for (const line of await Promise.all(said)) console.log(line);
  await Promise.all(all.map((w) => w.terminate()));
} else {
  const { loadVelt } = await glue("velt_web.mjs");
  const rt = await loadVelt(readFileSync(join(dir, "app.wasm")), { write });
  rt.enter(() => rt.exports.velt_start());
  const code = await rt.done;
  const { work, total, starts } = rt.exports;
  rt.exports.say(5);
  console.log(`ended ${code} work ${work(3, 1)} total ${total()} starts ${starts()} ${each(rt.exports)} ${again(rt.exports)}`);
}
