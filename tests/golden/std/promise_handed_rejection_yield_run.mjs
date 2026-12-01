// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function never() { return new Promise(() => {}); }
async function rejectsSoon(open, go) { await go; console.log("throwing"); open(); throw new Boom("soon"); }
async function holder(q) { return await never(); }
function busy(ms) { const until = performance.now() + ms; while (performance.now() < until) {} }
async function nextTurn(gate) { await gate; await yieldNow(); busy(1000); console.log("next turn"); }
async function main() {
  let open = () => {};
  const gate = new Promise((res) => { open = res; });
  const go = Promise.withResolvers();
  const c = nextTurn(gate);
  void holder(rejectsSoon(open, go.promise));
  await yieldNow();
  go.resolve();
  await sleep(2000);
  console.log("after");
  await c;
}
await main();
