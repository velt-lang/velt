class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function never() { return new Promise(() => {}); }
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function rejectsLater() { await sleep(2); console.log("throwing"); throw new Boom("later"); }
async function dropper(q) { await Promise.resolve(0); console.log("dropper ends"); }
async function quickDropper(q) { console.log("dropper ends"); }
async function holder(q) { return await never(); }
async function claimer(q) { await Promise.resolve(0); try { await q; } catch (e) { console.log("claimer caught"); } }
async function hops(q) { for (let i = 0; i < 4; i++) { await Promise.resolve(0); } try { await q; } catch (e) { console.log("hops caught"); } }
async function late(q) { await sleep(5); try { await q; } catch (e) { console.log("late caught"); } }
async function spin() { for (let i = 0; i < 2000; i++) { await yieldNow(); } console.log("spin done"); }
async function main() { const p = rejectsSoon(); const a = (dropper(p)); const b = (dropper(p)); await a; await b; await sleep(200); console.log("after"); }
await main();
