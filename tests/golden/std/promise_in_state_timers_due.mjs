class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const byName = new Map();
async function rejLate(w) { await sleep(3); console.log("throwing", w); throw new Boom(w); }
async function claim() { const q = byName.get("k0"); byName.delete("k0"); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } }
async function main() { byName.set("k0", rejLate("k0")); await sleep(3); await (claim()); console.log("done"); }
await main();
