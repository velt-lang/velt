// timing: see the .velt twin. Node never runs the timer during the microtask chain, so A's chain
// hops for 1000 ms.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let started = 0;
function never() { return new Promise(() => {}); }
function busy(ms) { const until = performance.now() + ms; while (performance.now() < until) {} }
async function rejectsA() { await Promise.resolve(0); throw new Boom("a"); }
async function rejectsB(open) { for (let i = 0; i < 10; i++) { await Promise.resolve(0); } console.log("throwing b"); open(); throw new Boom("b"); }
async function claimA(q) {
  const until = performance.now() + 1000;
  while (started === 0 && performance.now() < until) { await Promise.resolve(0); }
  for (let j = 0; j < 1000; j++) { await Promise.resolve(0); }
  try { await q; } catch (e) { console.log("caught a"); }
}
async function holder(q) { return await never(); }
async function timerTurn(gate) { await gate; await sleep(100); started = 1; busy(300); console.log("timer turn"); }
async function main() {
  let open = () => {};
  const gate = new Promise((res) => { open = res; });
  const t = timerTurn(gate);
  void claimA(rejectsA());
  void holder(rejectsB(open));
  await sleep(3000);
  console.log("after");
  await t;
}
await main();
