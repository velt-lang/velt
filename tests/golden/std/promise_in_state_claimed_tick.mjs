class Boom extends Error {}
const yieldNow = () => new Promise((r) => setImmediate(r));
let held = [];
async function rejSoon(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
async function tick() { await yieldNow(); console.log("tick"); }
async function park() { held.push(rejSoon("a")); }
async function main() { const t = tick(); await (park()); const q = held.pop(); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } await t; console.log("done"); }
await main();
