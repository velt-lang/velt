// The Node twin of tests/golden/std/promise_rejected_shared_never.velt.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function rejects() { await sleep(1); throw new Boom("no"); }
async function quietErr() { await sleep(1); return await never(); }
let caught = 0;
async function copy(i) { const p = rejects(); const q = p; try { await q; } catch (e) { caught += 1; } return await never(); }
async function settledFirst(i) { const r = await Promise.allSettled([rejects(), quietErr()]); return r.length + i; }
async function settledLast(i) { const r = await Promise.allSettled([quietErr(), rejects()]); return r.length + i; }
async function settledWidened(i) { const r = await Promise.allSettled([later(), rejects()]); return r.length + i; }
async function settledLeaf(i) { const r = await Promise.allSettled([rejects(), never()]); return r.length + i; }
async function main() {
  for (let i = 0; i < 50; i++) { void copy(i); void settledFirst(i); void settledLast(i); void settledWidened(i); void settledLeaf(i); }
  for (let k = 0; k < 200 && caught < 50; k++) await sleep(1);
  const r = await Promise.allSettled([rejects(), Promise.resolve(1)]);
  console.log("caught", caught, "settled", r.length, r[0].status);
}
await main();
