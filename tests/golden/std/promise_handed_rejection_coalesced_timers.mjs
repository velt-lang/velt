// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function spin(ms) { const end = performance.now() + ms; while (performance.now() < end) {} }
async function rejectsAt2() { await sleep(2); throw new Boom("first timer"); }
async function claimAt5(q) { await sleep(5); try { await q; } catch (e) { console.log("second timer took it"); } }
async function main() { const q = rejectsAt2(); void claimAt5(q); await yieldNow(); spin(20); await sleep(300); console.log("after"); }
await main();
