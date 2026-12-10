class Boom extends Error {}
const yieldNow = () => new Promise((r) => setImmediate(r));
async function rejMicro(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
async function rejYield(w) { await yieldNow(); console.log("throwing", w); throw new Boom(w); }
let held = [];
async function parkArg(a, b) { held.push(a); held.push(b); }
async function main() {
  await (parkArg(rejMicro("k0"), rejYield("k1")));
  for (let i = 0; i < 2; i++) { const q = held.shift(); if (q !== undefined) { try { await q; } catch (e) { console.log("caught", i); } } }
  console.log("done");
}
await main();
