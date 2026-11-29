// The Node twin of tests/golden/std/promise_settled_widened_never.velt.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function quietErr() { await sleep(1); return await never(); }
async function okErr() { await sleep(1); return 1; }
async function soon(n) { await sleep(1); return n; }
async function mixed(i) { const r = await Promise.allSettled([later(), quietErr()]); return r.length + i; }
async function wide(i) { const ps = [later()]; const r = await Promise.allSettled(ps); return r.length + i; }
async function oneSettles(i) { const r = await Promise.allSettled([later(), okErr()]); return r.length + i; }
async function copied(i) { const ps = [later()]; const r = await Promise.all(ps.slice()); return r[0] + i; }
async function main() {
  for (let i = 0; i < 50; i++) { void mixed(i); void wide(i); void oneSettles(i); void copied(i); }
  const r = await Promise.allSettled([soon(1), okErr(), soon(2)]);
  let sum = 0;
  for (const s of r) if (s.status === "fulfilled") sum += s.value;
  console.log("settled", r.length, sum);
}
await main();
