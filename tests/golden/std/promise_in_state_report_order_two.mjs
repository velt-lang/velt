class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejNow(w) { console.log("throwing", w); throw new Boom(w); }
async function rejSoon(w) { await Promise.resolve(0); console.log("throwing", w); throw new Boom(w); }
let held = [];
async function main() { held.push(rejNow("k0")); const hs = [rejSoon("other"), rejSoon("third")]; await Promise.resolve(0); await Promise.resolve(0); hs.pop(); hs.pop(); await sleep(5); held.pop(); console.log("done"); }
await main();
