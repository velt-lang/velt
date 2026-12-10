class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let held = [];
async function rejNow(w) { console.log("throwing", w); throw new Boom(w); }
async function parkArg(q) { held.push(q); }
async function main() { await (parkArg(rejNow("k0"))); await sleep(5); const q = held.pop(); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } console.log("done"); }
await main();
