class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
const byName = new Map();
async function rejAfterYield(w) { await yieldNow(); console.log("throwing", w); throw new Boom(w); }
async function claimAfterYield() { await yieldNow(); console.log("second"); const q = byName.get("k0"); byName.delete("k0"); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } }
async function main() { byName.set("k0", rejAfterYield("k0")); const c = claimAfterYield(); await sleep(20); await c; console.log("done"); }
await main();
