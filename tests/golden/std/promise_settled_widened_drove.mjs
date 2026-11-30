// The Node twin of tests/golden/std/promise_settled_widened_drove.velt.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function soonL(n) { await sleep(1); return n; }
async function take(i) { const ps = [soonL(i)]; const c = ps.slice(); return await c[0]; }
async function drv(i) { const v = await take(i); await sleep(2); await sleep(2); return v; }
async function direct(i) { const ps = [soonL(i)]; const c = ps.slice(); return await c[0]; }
async function after(i) { const v = await direct(i); await sleep(2); await sleep(2); return v; }
async function group(i) { const a = drv(i); const b = after(i); await sleep(1); return (await a) + (await b); }
async function main() {
  const ks = [];
  for (let i = 0; i < 20; i++) ks.push(group(i));
  let t = 0;
  for (let i = 0; i < 20; i++) t += await group(i);
  for (const k of ks) t += await k;
  console.log("t", t);
}
await main();
