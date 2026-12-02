class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejNow(w) { console.log("throwing", w); throw new Boom(w); }
async function rejSoon(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
let held = [];
async function main() { held.push(rejNow("k0")); rejSoon("other"); rejSoon("third"); await sleep(5); held.pop(); console.log("done"); }
await main();
