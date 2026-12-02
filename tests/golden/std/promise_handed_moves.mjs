// The executor's moves are not observable in Node: the same results, one thread.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
async function holdOne(q) { return await q; }
async function oneValue() { return 1; }
function busy(ms) { const until = performance.now() + ms; while (performance.now() < until) {} }
async function worker(i, rounds) { let sum = 0; for (let r = 0; r < rounds; r++) { busy(0.2); sum += i + r; await yieldNow(); } return sum; }
async function burst(n, rounds) { const all = []; for (let i = 0; i < n; i++) all.push(worker(i, rounds)); let total = 0; for (const p of all) total += await p; return total; }
async function answers(n) {
  const all = [];
  for (let i = 0; i < n; i++) all.push((async () => { await sleep(1); let s = 0; for (let r = 0; r < 20; r++) { s += r; await yieldNow(); } return s; })());
  let total = 0; for (const p of all) total += await p; return total;
}
async function main() {
  const handed = await holdOne(oneValue());
  console.log(`handed ${handed}`);
  console.log(`burst ${await burst(64, 40)}`);
  const queued = [];
  for (let i = 0; i < 16; i++) queued.push(worker(i, 4));
  busy(60);
  let total = 0; for (const p of queued) total += await p;
  console.log(`stalled ${total}`);
  console.log(`answers ${await answers(32)}`);
  await sleep(300);
  console.log(`burst ${await burst(16, 10)}`);
}
await main();
