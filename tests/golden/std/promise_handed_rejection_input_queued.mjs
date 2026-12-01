// timing: see the .velt twin. The read is of Node's own binary, slow enough to end during the run.
import { readFile } from "node:fs/promises";
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function spin(ms) { const end = performance.now() + ms; while (performance.now() < end) {} }
async function rejectsAfterInput(go) { await go; spin(200); throw new Boom("late"); }
async function claimAfterRead(f, q) { try { await readFile(f); } catch (e) {} try { await q; } catch (e) { console.log("late claim took it"); } }
async function run(f) { const go = Promise.withResolvers(); const q = rejectsAfterInput(go.promise); void claimAfterRead(f, q); await yieldNow(); go.resolve(); }
async function main() { void run(process.execPath); await sleep(300); console.log("after"); }
await main();
