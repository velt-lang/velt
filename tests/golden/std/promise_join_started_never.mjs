// The Node twin of tests/golden/std/promise_join_started_never.velt.
class Closed extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function one(p) { return await p; }
async function viaAll(i) { const each = [one(never()), one(never())]; await Promise.all(each); return i; }
async function later() { await sleep(1); return await never(); }
async function viaAllLater(i) { const each = [later(), later()]; await Promise.all(each); return i; }
async function wrap() { const each = [later(), later()]; const r = await Promise.all(each); return r.length; }
async function mid() { const each = [wrap(), wrap()]; const r = await Promise.all(each); return r.length; }
async function viaNested(i) { const outer = [mid(), mid()]; const r = await Promise.all(outer); return r.length + i; }
async function viaShared(i) { const s = later(); return await Promise.race([one(s), s]); }
async function viaSharedAny(i) { const s = never(); return await Promise.any([s, s]); }
async function viaRace(i) { const each = [one(never())]; return await Promise.race(each); }
async function viaAny(i) { return await Promise.any([never(), never()]); }
let landed = 0;
async function late(n) { await sleep(1); if (n < 0) throw new Closed(`no ${n}`); landed += n; return n; }
async function main() {
  for (let i = 0; i < 100; i++) { void viaAll(i); void viaAllLater(i); void viaRace(i); void viaAny(i); void viaNested(i); void viaShared(i); void viaSharedAny(i); }
  const ok = [late(1), late(2), late(3)];
  console.log("all", (await Promise.all(ok)).join(","));
  const bad = [late(10), late(-1), late(20)];
  try { await Promise.all(bad); } catch (e) { console.log("caught", e.message); }
  const won = await Promise.race([late(100), sleep(50).then(() => -1)]);
  for (let i = 0; i < 100 && landed < 136; i++) await sleep(1);
  console.log("race", won, "landed", landed);
}
await main();
