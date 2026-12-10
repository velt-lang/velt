class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const byName = new Map();
async function rejLate(w) { await sleep(3); console.log("throwing", w); throw new Boom(w); }
async function park() { byName.set("a", rejLate("a")); byName.set("b", rejLate("b")); }
async function main() { await (park()); await sleep(50); console.log("after"); }
await main();
