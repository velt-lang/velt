// timing: the senders' work and main's sleep are what is tested (see the .velt twin).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function one(p) { return await p; }
function work(ms) { const until = performance.now() + ms; while (performance.now() < until) {} }
async function a(i) {
  const p = one(later());
  void one(p);
  work(4);
  return await never();
}
async function main() {
  for (let i = 0; i < 20; i++) { void a(i); }
  await sleep(300);
  console.log("done");
}
await main();
