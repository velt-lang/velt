// timing: the 20 ms of work is what is tested: a stalled worker, whose queued claimer moves.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function claimer(q) { try { await q; } catch (e) { console.log("caught"); } }
async function main() {
  const p = rejectsSoon();
  const a = claimer(p);
  const until = performance.now() + 20;
  while (performance.now() < until) {}
  await a;
  await sleep(250);
  console.log("after");
}
await main();
