class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let held = [];
async function rejectsSoon(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
async function gate() { held.push(Promise.resolve(1)); const z = held.pop(); if (z !== undefined) { await z; } }
async function untouched() { const q = rejectsSoon("untouched"); await Promise.resolve(0); await Promise.resolve(0); }
async function main() {
  await gate();
  const p = rejectsSoon("main-first");
  await Promise.resolve(0);
  await Promise.resolve(0);
  await (untouched());
  await sleep(5);
  try { await p; } catch (e) { console.log("caught"); }
}
await main();
