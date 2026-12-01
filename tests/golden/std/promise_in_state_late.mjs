class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let held = [];
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("soon"); }
async function park() { held.push(rejectsSoon()); }
async function main() {
  await (park());
  await sleep(200);
  console.log("after");
  const q = held.pop();
  if (q !== undefined) { try { await q; } catch (e) { console.log("caught"); } }
}
await main();
