// The Node twin of tests/golden/std/promise_unawaited_never.velt.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function laterM() { await Promise.resolve(0); return await never(); }
async function laterY() { await sleep(1); await new Promise((r) => setImmediate(r)); return await never(); }
async function soon() { await sleep(2); return 5; }
async function one(p) { return await p; }
async function fails() { await sleep(1); throw new Boom("no"); }
let reached = 0;
let settled = 0;
async function direct(i) { const p = one(never()); const a = await never(); return a + i + (await p); }
async function viaLater(i) { const p = one(later()); const a = await never(); return a + i + (await p); }
async function slept(i) { const p = later(); const a = await never(); return a + i + (await p); }
async function deep(i) { const p = one(one(later())); const a = await never(); return a + i + (await p); }
async function deepMicro(i) { const p = one(one(laterM())); const a = await never(); return a + i + (await p); }
async function deeper(i) { const p = one(one(one(laterY()))); const a = await never(); return a + i + (await p); }
async function voidDeep(i) { void one(one(later())); return await never(); }
async function droppedDeep(i) { { const p = one(one(laterM())); } await sleep(2); return await never(); }
let gone = 0;
async function dropsIt(p) { const q = p; await sleep(1); gone += 1; }
async function handedOver(i) { const p = one(never()); await sleep(1); void dropsIt(p); return await never(); }
async function settles(i) { const p = soon(); const a = await never(); return a + i + (await p); }
async function awaitedLater(i) { const p = one(never()); await sleep(2); reached += 1; return await p; }
async function shared(i) { const p = one(never()); const q = p; await sleep(1); reached += 1; return (await q) + (await p); }
async function joined(i) { const p = one(never()); await sleep(1); reached += 1; return (await Promise.all([p]))[0]; }
async function raced(i) { const p = one(later()); await sleep(2); reached += 1; return await Promise.race([p, never()]); }
async function dropped(i) { { const p = one(never()); } return await never(); }
async function caught(i) { const p = one(never()); try { return await fails(); } catch (e) { reached += 1; return await p; } }
async function held(i) { const p = one(soon()); await sleep(1); const v = await p; settled += v; return await never(); }
async function main() {
  for (let i = 0; i < 50; i++) {
    void direct(i); void viaLater(i); void slept(i); void settles(i); void deep(i); void deepMicro(i); void deeper(i); void voidDeep(i); void droppedDeep(i); void handedOver(i); void awaitedLater(i); void shared(i);
    void joined(i); void raced(i); void dropped(i); void caught(i); void held(i);
  }
  for (let k = 0; k < 200 && (reached < 250 || settled < 250 || gone < 50); k++) await sleep(1);
  console.log("reached", reached, "settled", settled);
}
await main();
