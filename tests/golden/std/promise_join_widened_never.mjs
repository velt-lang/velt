// The Node twin of tests/golden/std/promise_join_widened_never.velt.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function rejects() { await sleep(1); throw new Boom("no"); }
async function rejectsNow() { throw new Boom("now"); }
async function quietErr() { await sleep(1); return await never(); }
async function soon(n) { await sleep(1); return n; }
let landed = 0;
async function anyFirst(i) { return await Promise.any([rejects(), later()]); }
async function anyLast(i) { return await Promise.any([later(), rejects()]); }
async function anyNow(i) { return await Promise.any([rejectsNow(), later()]); }
async function anyLeaf(i) { return await Promise.any([rejects(), never()]); }
async function anyTwo(i) { return await Promise.any([rejects(), rejects(), later()]); }
async function raceMixed(i) { return await Promise.race([later(), quietErr()]); }
async function anyMixed(i) { return await Promise.any([later(), quietErr()]); }
async function raceWide(i) { const each = [later()]; return await Promise.race(each); }
async function rejectsLate() { await sleep(3); throw new Boom("late"); }
let caught = 0;
async function allGivesUp(i) { try { const each = [later(), rejectsLate()]; const r = await Promise.all(each); return r[0]; } catch (e) { caught += 1; return 1; } }
async function settles(i) { const r = await Promise.all([soon(i), rejectsNever()]); return r[0]; }
async function rejectsNever() { return await soon(1); }
async function main() {
  for (let i = 0; i < 50; i++) {
    void anyFirst(i); void anyLast(i); void anyNow(i); void anyLeaf(i);
    void anyTwo(i); void raceMixed(i); void anyMixed(i); void raceWide(i); void allGivesUp(i);
  }
  const done = [];
  for (let i = 0; i < 5; i++) done.push(settles(i));
  for (const p of done) landed += await p;
  for (let i = 0; i < 200 && caught < 50; i++) await sleep(1);
  console.log("landed", landed, "caught", caught);
}
await main();
