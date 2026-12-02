// timing: see the .velt twin.
class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const yieldNow = () => new Promise((r) => setImmediate(r));
function never() { return new Promise(() => {}); }
async function rejectsAfter(gate) { await gate; console.log("throwing"); throw new Boom("soon"); }
async function holder(q) { return await never(); }
function busy(ms) { const until = performance.now() + ms; while (performance.now() < until) {} }
async function yielder(gate) { await gate; await yieldNow(); busy(300); console.log("next turn"); }
async function rejecter(gate) { void holder(rejectsAfter(gate)); return await never(); }
async function main() {
  let open = () => {};
  const gate = new Promise((res) => { open = res; });
  const c = yielder(gate);
  void rejecter(gate);
  await yieldNow();
  open();
  await sleep(1000);
  console.log("after");
  await c;
}
await main();
