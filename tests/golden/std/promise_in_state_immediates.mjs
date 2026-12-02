class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const byName = new Map();
async function rejNow(w) { console.log("throwing", w); throw new Boom(w); }
async function claim() { const q = byName.get("k0"); byName.delete("k0"); if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } } }
async function main() {
  setImmediate(async () => { byName.set("k0", rejNow("k0")); });
  setImmediate(async () => { console.log("second"); await claim(); });
  await sleep(20); console.log("done");
}
await main();
