// Node twin of hop.velt (#5066): a task behind its 20 Hz schedule doing UNITS of work per tick
// (LATE=1: always behind, setTimeout 0 each tick), and a task reading a small file READS times in a
// row once a second, ROUNDS times: each round's time and the busy ticks that ran during it.
import { readFile } from "node:fs/promises";

const envNum = (n, d) => { const v = parseInt(process.env[n] ?? ""); return v >= 0 ? v : d; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function work(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.sqrt(i + (s % 7));
  return s;
}

let done = false;
let ticksNow = 0;

async function busy(units) {
  let sink = 0, due = performance.now(), ticks = 0;
  while (!done) {
    sink += work(units);
    ticks++; ticksNow++;
    due += 50;
    const wait = envNum("LATE", 0) > 0 ? 0 : due - performance.now();
    await sleep(wait > 0 ? Math.ceil(wait) : 0);
  }
  console.log(`busy ticks ${ticks} ${sink > 0}`);
}

async function reader(rounds, reads, path) {
  const all = [], turns = [];
  for (let r = 0; r < rounds; r++) {
    await sleep(1000);
    const t0 = performance.now(), k0 = ticksNow;
    let n = 0;
    for (let i = 0; i < reads; i++) n += (await readFile(path, "utf8")).length;
    const ms = performance.now() - t0;
    all.push(ms); turns.push(ticksNow - k0);
    console.log(`round ${r} ${reads} reads ${ms.toFixed(1)} ms (${n > 0})`);
  }
  all.sort((a, b) => a - b); turns.sort((a, b) => a - b);
  console.log(`TURNS median ${turns[Math.trunc(turns.length / 2)]} min ${turns[0]} max ${turns[turns.length - 1]}`);
  console.log(`RESULT median ${all[Math.trunc(all.length / 2)].toFixed(1)} max ${all[all.length - 1].toFixed(1)}`);
  done = true;
}

let best = 1e9, cal = 0;
for (let i = 0; i < 20; i++) {
  const c0 = performance.now();
  cal += work(100000);
  best = Math.min(best, performance.now() - c0);
}
const units = envNum("UNITS", 0) > 0 ? envNum("UNITS", 0) : Math.floor(100000 * 10 / best);
const path = process.env.HOP_FILE ?? "/proc/self/stat";
console.log(`10 ms of work = ${units} units (${cal > 0}) file ${path}`);
const b = envNum("BUSY", 1) > 0 ? busy(units) : null;
await reader(envNum("ROUNDS", 20), envNum("READS", 15), path);
if (b) await b;
