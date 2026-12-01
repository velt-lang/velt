import { readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { randomUUID } from "node:crypto";
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let STOP = 0;
async function rejects(n) { await Promise.resolve(0); throw new Boom("r" + n.toString()); }
async function claimSame(q, hops) { for (let i = 0; i < hops; i++) { await Promise.resolve(0); } try { await q; } catch (e) {} }
async function read(f) { try { return await readFile(f, "utf8"); } catch (e) { return "failed"; } }
async function claimAfterRead(f, q) { console.log(`read ${await read(f)}`); try { await q; } catch (e) { console.log("late claim took it"); } }
async function reader(f) { while (STOP === 0) { if ((await read(f)) !== "failed") { console.log("read something"); } } }
async function main() {
  const f = `${tmpdir()}/velt-handed-read-${randomUUID()}.txt`;
  const r = reader(f);
  for (let n = 0; n < 300; n++) { void claimSame(rejects(n), n % 7); if (n % 10 === 0) { await sleep(0); } }
  await sleep(20);
  console.log("claims done");
  void claimAfterRead(f, rejects(999));
  await sleep(1000);
  console.log("after");
  STOP = 1;
  await r;
}
await main();
