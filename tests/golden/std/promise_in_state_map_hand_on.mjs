class Boom extends Error {}
const byName = new Map();
async function rejSoon(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
async function park() { byName.set("k0", rejSoon("k0")); }
async function holder(q) { try { await q; } catch (e) { console.log("caught"); } }
async function main() { await (park()); const q = byName.get("k0"); byName.delete("k0"); if (q !== undefined) { await (holder(q)); } console.log("done"); }
await main();
