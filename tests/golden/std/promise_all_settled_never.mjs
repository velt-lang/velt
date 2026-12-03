// The Node twin of tests/golden/std/promise_all_settled_never.velt.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
function timeout(p, ms) {
  let t;
  const timer = new Promise((_, rej) => { t = setTimeout(() => rej(new Error("timeout")), ms); });
  return Promise.race([p, timer]).finally(() => clearTimeout(t));
}
async function settles(i) { const r = await Promise.allSettled([never(), never()]); return r.length + i; }
async function later() { await sleep(1); return await never(); }
async function one(p) { return await p; }
async function settlesLater(i) { const r = await Promise.allSettled([later(), later()]); return r.length + i; }
async function settlesShared(i) { const s = later(); const r = await Promise.allSettled([one(s), one(s)]); return r.length + i; }
let held = 0;
let allHeld = () => {};
async function racing() { return await Promise.race([later(), later()]); }
async function anyOf() { return await Promise.any([later(), one(never())]); }
async function racesRaces() { return await Promise.race([racing(), one(never())]); }
async function anyAnys() { return await Promise.any([anyOf(), anyOf()]); }
async function settlesJoins(i) { const r = await Promise.allSettled([racing(), racesRaces()]); const s = await Promise.allSettled([anyOf(), anyAnys()]); return r.length + s.length + i; }
async function holder(p) { try { await timeout(p, 5); } catch (e) { console.log("timed out"); } held += 1; if (held === 3) allHeld(); }
async function handsOn(i) {
  const ps = [never()];
  const all = Promise.allSettled(ps);
  await sleep(1);
  void holder(ps[0]);
  const r = await all;
  return r.length + i;
}
async function main() {
  for (let i = 0; i < 100; i++) { void settles(i); void settlesLater(i); void settlesShared(i); void settlesJoins(i); }
  const holdersDone = new Promise((res) => { allHeld = res; });
  for (let i = 0; i < 3; i++) void handsOn(i);
  await holdersDone;
  const r = await Promise.allSettled([Promise.resolve(1), sleep(1).then(() => 2)]);
  console.log("settled", r.length);
}
await main();
