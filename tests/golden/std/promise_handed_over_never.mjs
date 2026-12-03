const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function never() { return new Promise(() => {}); }
async function later() { await sleep(1); return await never(); }
async function soon() { await sleep(2); return 5; }
async function one(p) { return await p; }
let got = 0;
let gone = 0;
async function counted(p) { const v = await p; got += v; }
async function holds(p) { const q = p; await sleep(1); gone += 1; }
async function waits(i) { const p = one(never()); await sleep(1); void one(p); return await never(); }
async function waitsLater(i) { const p = one(later()); void one(p); return await never(); }
async function returns(i) { const p = one(never()); await sleep(1); void one(p); return 1; }
async function held(i) { const p = one(never()); await sleep(1); void holds(p); return await never(); }
async function settles(i) { const p = one(soon()); void counted(p); return await never(); }
async function sleeping(i) { const p = one(soon()); await sleep(1); void counted(p); return 1; }
async function main() {
  for (let i = 0; i < 20; i++) {
    void waits(i); void waitsLater(i); void returns(i); void held(i); void settles(i); void sleeping(i);
  }
  for (let k = 0; k < 200 && (got < 200 || gone < 20); k++) await sleep(1);
  console.log("got", got, "gone", gone);
}
await main();
