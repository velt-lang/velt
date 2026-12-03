// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function holder(q) { await sleep(200); return 0; }
async function work() { await Promise.resolve(0); }
let stop = false;
async function spawner() { while (!stop) { void work(); void work(); await yieldNow(); } }
async function main() {
  const ts = [];
  for (let i = 0; i < 4; i++) { ts.push(spawner()); }
  await sleep(5);
  const p = rejectsSoon();
  void holder(p);
  await sleep(300);
  console.log("after");
  stop = true;
  for (const t of ts) { await t; }
}
await main();
