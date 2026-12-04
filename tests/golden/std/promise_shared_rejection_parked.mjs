class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function rejects() { await sleep(1); throw new Boom("nobody"); }
async function holder() { const p = rejects(); const q = p; const r = q; return await never(); }
async function main() { void holder(); await sleep(30); console.log("not reached"); }
await main();
