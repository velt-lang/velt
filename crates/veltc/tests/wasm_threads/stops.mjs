// How many workers a run made, and how many of them still ran when it told its end.
import { readFileSync } from "node:fs";
import threads from "node:worker_threads";
import { runVelt } from "./velt_threads.mjs";

let made = 0;
let left = 0;
threads.Worker = class extends threads.Worker {
  constructor(...args) {
    super(...args);
    made++;
    left++;
    this.once("exit", () => left--);
  }
};

const run = (options) =>
  runVelt(readFileSync(process.argv[2]), { workers: Number(process.env.VELT_THREADS), ...options });
const code = await run({ write() {} });
console.log(`ended with ${code}: ${made > 1} ${left}`);
const reason = await run({ host: "data:text/javascript,throw new Error('no host')" }).catch((e) => e.message);
console.log(`${reason}: ${left}`);
