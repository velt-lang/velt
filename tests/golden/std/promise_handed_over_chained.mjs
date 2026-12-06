// timing: main waits until every task got as far as it can (see the .velt twin).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function one(p) { return await p; }
async function two() { const p = one(one(later())); void one(p); return await never(); }
async function three() { const p = one(one(one(later()))); void one(p); return await never(); }
async function four() { const p = one(one(one(one(later())))); void one(p); return await never(); }
async function main() {
  for (let i = 0; i < 5; i++) { void two(); void three(); void four(); }
  await sleep(30);
  console.log("done");
}
await main();
