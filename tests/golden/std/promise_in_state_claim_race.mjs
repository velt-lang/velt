class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const byName = new Map();
const N = 16;
async function rejects() { await Promise.resolve(0); throw new Boom("x"); }
async function park() { for (let i = 0; i < N; i++) { byName.set(`k${i}`, rejects()); } }
async function claim(key) {
  const q = byName.get(key);
  byName.delete(key);
  if (q !== undefined) { try { await q; } catch (e) {} }
}
async function other() { const q = rejects(); await Promise.resolve(0); }
async function main() {
  await (park());
  await (other());
  await sleep(0);
  const hs = [];
  for (let i = 0; i < N; i++) { hs.push(claim(`k${i}`)); hs.push(claim(`k${i}`)); }
  for (const h of hs) { await h; }
}
await main();
