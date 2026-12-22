// A method returning a sync-or-async result, called directly, through `any`, and an arrow
// called through `any`: the promise runs at the call, as in JavaScript.
async function work(t) {
  console.log(`start ${t}`);
  await null;
  console.log(`end ${t}`);
  return t;
}
class Box {
  step(t) {
    return work(t);
  }
}
async function main() {
  const b = new Box();
  const r1 = b.step("method");
  console.log("after method");
  await r1;
  const a = b;
  const r2 = a.step("any method");
  console.log("after any method");
  await r2;
  const h = (t) => work(t);
  const r3 = h("any arrow");
  console.log("after any arrow");
  await r3;
}
await main();
