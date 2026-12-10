class Boom extends Error {}
let held = [];
const byName = new Map();
let later = null;
async function rejectsSoon(what) { await Promise.resolve(0); console.log("throwing", what); throw new Boom(what); }
async function park() { held.push(rejectsSoon("array")); }
async function parkNamed() { byName.set("a", rejectsSoon("map")); }
async function parkClosure() { const p = rejectsSoon("closure"); later = () => p; }
async function claimNamed() { const q = byName.get("a"); byName.delete("a"); if (q !== undefined) { try { await q; } catch (e) { console.log("map caught"); } } }
async function main() {
  await (park());
  const q = held.pop();
  if (q !== undefined) { try { await q; } catch (e) { console.log("array caught"); } }
  await (parkNamed());
  await (claimNamed());
  await (parkClosure());
  const f = later;
  later = null;
  if (f !== null) { try { await f(); } catch (e) { console.log("closure caught"); } }
  console.log("done");
}
await main();
