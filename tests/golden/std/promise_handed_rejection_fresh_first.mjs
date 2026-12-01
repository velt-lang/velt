import { readFile } from "node:fs/promises";
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function spin(ms) { const end = performance.now() + ms; while (performance.now() < end) {} }
async function rejectsAfterInput(go) { await go; spin(200); throw new Boom("late"); }
async function claimAfterRead(f, q) { try { await readFile(f); } catch (e) {} try { await q; } catch (e) { console.log("late claim took it"); } }
async function run(f) { const go = Promise.withResolvers(); const q = rejectsAfterInput(go.promise); void claimAfterRead(f, q); await yieldNow(); go.resolve(); }
// The read of a missing file ends at once in Node, before `go` resolves; reading the node binary
// ends during the 200 ms run, as the missing file's read does under Velt.
async function main() { await run(process.execPath); await sleep(300); console.log("after"); }
await main();
