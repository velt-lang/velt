// timing: the sleeps order the hand-overs and the settles, which is what is tested (see the .velt twin).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() {
  return new Promise((_res) => {});
}
async function one(p) {
  return await p;
}
async function later() {
  await sleep(5);
  return 7;
}
async function hold(p) {
  await sleep(2);
  return 0;
}
let got = 0;
async function take(p) {
  const v = await p;
  got += v;
  return 0;
}
async function both() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (one(p));
  void (one(q));
  return await never();
}
async function origOnly() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (one(p));
  void q;
  return await never();
}
async function keepsCopy() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (one(p));
  return await q;
}
async function dropsEarly() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (hold(p));
  return await q;
}
async function settles() {
  const p = one(later());
  await sleep(1);
  const q = p;
  void (take(p));
  const v = await q;
  got += v;
  return 0;
}
async function main() {
  for (let i = 0; i < 5; i++) {
    void (both());
    void (origOnly());
    void (keepsCopy());
    void (dropsEarly());
    void (settles());
  }
  // timing: main waits until every task got as far as it can.
  await sleep(200);
  console.log("got", got);
}
await main();
