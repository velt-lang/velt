import { readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function spin(ms) { const end = performance.now() + ms; while (performance.now() < end) {} }
async function rejects() { await Promise.resolve(0); throw new Boom("soon"); }
async function busy() { spin(300); }
async function claimAfterRead(go, f, q) { await go; try { await readFile(f); } catch (e) { console.log("read failed"); } try { await q; } catch (e) { console.log("late claim took it"); } }
async function main() {
  const go = Promise.withResolvers();
  const q = rejects();
  void claimAfterRead(go.promise, `${tmpdir()}/velt-missing-${randomUUID()}`, q);
  await Promise.resolve(0);
  await Promise.resolve(0);
  void busy();
  go.resolve();
  await sleep(1000);
  console.log("after");
}
await main();
