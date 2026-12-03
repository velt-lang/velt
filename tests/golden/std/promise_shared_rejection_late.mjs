class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejects() { await sleep(1); throw new Boom("late"); }
async function main() { const p = rejects(); const q = p; await sleep(20); try { await q; } catch (e) { console.log("late caught"); } }
await main();
