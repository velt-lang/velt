// timing: the sleeps order the hand-overs and the settles, which is what is tested (see the .velt twin).
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() {
  return new Promise((_res) => {});
}

async function one(p) {
  return await p;
}

async function two(q) {
  return await one(q);
}

async function lateOne(q) {
  // timing: the copy is awaited after its proxy waits in the hub, which is what is tested.
  await sleep(3);
  return await q;
}

async function hold(q) {
  // timing: the copy is held for a while, then dropped unawaited.
  await sleep(2);
  return 0;
}

async function later() {
  // timing: the promise settles after the copy was handed over.
  await sleep(5);
  return 7;
}

let got = 0;

async function take(q) {
  const v = await q;
  got += v;
  return 0;
}

async function awaits() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (one(q));
  return await p;
}

async function twoKept() {
  const p = one(never());
  await sleep(1);
  const q = p;
  const r = p;
  void (one(q));
  void (one(r));
  return await p;
}

async function nested() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (two(q));
  return await p;
}

async function lateWait() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (lateOne(q));
  return await p;
}

async function holds() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (hold(q));
  return await p;
}

async function claimed() {
  const p = one(later());
  await sleep(1);
  const q = p;
  const taker = take(q);
  const v = await p;
  await taker;
  return v;
}

async function giver(q) {
  await sleep(2);
  void (one(q));
  return 0;
}
async function viaGiver() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void giver(q);
  return await p;
}
async function listLate() {
  const p = one(never());
  await sleep(1);
  const q = p;
  void (one(q));
  await sleep(2);
  return await p;
}
async function napThenNever() {
  await sleep(1);
  return await never();
}
async function timerFirst() {
  const p = one(napThenNever());
  const q = p;
  void (one(q));
  return await p;
}
async function main() {
  const settled = [];
  for (let i = 0; i < 5; i++) {
    void (awaits());
    void (twoKept());
    void (nested());
    void (lateWait());
    void (holds());
    settled.push(claimed());
    void (viaGiver());
    void (listLate());
    void (timerFirst());
  }
  await Promise.all(settled);
  console.log("got", got);
}

await main();
