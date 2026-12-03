class Boom extends Error {}
const yieldNow = () => new Promise((r) => setImmediate(r));
async function rejectsSoon() { await Promise.resolve(0); throw new Boom("soon"); }
let caught = 0;
let stop = false;
async function hopsThenClaim(q, hops) { for (let i = 0; i < hops; i++) { await Promise.resolve(0); } try { await q; } catch (e) { caught += 1; } }
async function spinUntilStop() { while (!stop) { await yieldNow(); } }
async function main() {
  const s = spinUntilStop();
  const s2 = spinUntilStop();
  const s3 = spinUntilStop();
  const s4 = spinUntilStop();
  for (let i = 0; i < 20000; i++) { const a = hopsThenClaim(rejectsSoon(), i % 9); await a; }
  stop = true;
  await s;
  await s2;
  await s3;
  await s4;
  console.log("done", caught);
}
await main();
