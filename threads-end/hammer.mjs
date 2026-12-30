// hammer.mjs <glue> <module> <workers> <rounds> <mode>: workers of the glue stopped at a random moment of their start
import { Worker } from "node:worker_threads"; import { readFileSync } from "node:fs"; import { pathToFileURL } from "node:url";
const [glue, file, n, rounds, mode] = process.argv.slice(2);
const module = await WebAssembly.compile(readFileSync(file)); const url = pathToFileURL(glue);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let r = 0; r < +rounds; r++) {
  const memory = new WebAssembly.Memory({ initial: 512, maximum: 32768, shared: true });
  const all = []; for (let i = 0; i < +n; i++) { const w = new Worker(url); w.on("error", (e) => { console.error("worker error", e); }); w.postMessage({ tag: "velt-thread", module, memory, count: +n, origin: performance.timeOrigin }); all.push(w); }
  await sleep(mode === "late" ? 1000 : Math.random() * 70);
  if (mode === "exit" && r === +rounds - 1) break;
  const ends = all.map((w) => w.terminate()); if (mode !== "exit") await Promise.all(ends);
}
process.exit(0);
