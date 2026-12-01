// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function work() { await Promise.resolve(0); return 1; }
async function holder(q) { await sleep(200); return 0; }
async function main() {
  const p = rejectsSoon();
  void holder(p);
  let n = 0;
  for (let i = 0; i < 2000; i++) { n += await work(); }
  console.log("loop done", n);
  await sleep(300);
  console.log("not reached");
}
await main();
