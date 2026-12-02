class Boom extends Error {}
const yieldNow = () => new Promise((r) => setImmediate(r));
async function rejNow(w) { console.log("throwing", w); throw new Boom(w); }
let held = [];
async function tick() { await yieldNow(); console.log("tick"); }
async function parkArg(a) { held.push(a); }
async function claim() { const q = held.pop(); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } }
async function main() { const t = tick(); await (parkArg(rejNow("k0"))); await (claim()); await t; console.log("done"); }
await main();
