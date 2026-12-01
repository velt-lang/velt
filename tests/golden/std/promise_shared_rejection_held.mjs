class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejects() { await sleep(1); throw new Boom("held"); }
async function main() { const p = rejects(); const q = p; const r = p; await sleep(20); console.log("not reached"); }
await main();
