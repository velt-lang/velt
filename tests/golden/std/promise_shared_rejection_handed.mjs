class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function claimer(q) { await Promise.resolve(0); try { await q; } catch (e) { console.log("claimer caught"); } }
async function main() { const p = rejectsSoon(); const j = claimer(p); await j; await sleep(10); console.log("end"); }
await main();
