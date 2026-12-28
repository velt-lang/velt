// What ends a run besides the program itself: a start that fails, an error of the page's `write`,
// a wrong number of workers. Each rejects, and no worker is left to keep this process alive.
import { readFileSync } from "node:fs";
import { runVelt } from "./velt_threads.mjs";

const module = readFileSync(process.argv[2]);
const workers = Number(process.env.VELT_THREADS);
const say = async (what, source, options) => {
  try {
    console.log(what, await runVelt(source, options));
  } catch (error) {
    // The engine's own sentences differ by its version.
    console.log(what, error.name, /^(velt:|the page)/.test(error.message) ? error.message : "");
  }
};

const twice = new ArrayBuffer(16);
await say("transfer:", module, { workers, data: { twice }, transfer: [twice, twice] });
await say("module:", new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]), { workers });
let lines = 0;
await say("write:", module, {
  workers,
  write: () => {
    lines++;
    throw new RangeError("the page's own");
  },
});
console.log("writes heard:", lines);
for (const wrong of [0, -1, 1.5, NaN, Infinity, 1e9]) await say(`workers ${wrong}:`, module, { workers: wrong });
await say("whole:", module, { workers, write: () => {} });
