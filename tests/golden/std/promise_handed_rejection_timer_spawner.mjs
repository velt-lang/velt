// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function work() { await Promise.resolve(0); }
async function holder(q) { await sleep(200); return 0; }
let stop = false;
async function ticker() { while (!stop) { await sleep(1); for (let i = 0; i < 20; i++) { void work(); } } }
async function main() {
  const t = ticker();
  await sleep(5);
  const p = rejectsSoon();
  void holder(p);
  await sleep(300);
  stop = true;
  await t;
  console.log("not reached");
}
await main();
