// A sync-or-async result kept through every way a call can keep it (an `any` call, `map`,
// `Promise.resolve`, a named function, an object field): its promise runs at the call, as in
// JavaScript, though the function returned it unstarted.
async function work(t) {
  console.log(`start ${t}`);
  await null;
  console.log(`end ${t}`);
  return t;
}

function pick() {
  return work;
}
function named(t) {
  return work(t);
}
async function main() {
  const f = pick();
  const r = f("any");
  console.log("after any");
  await r;
  const g = pick();
  const all = ["m1", "m2"].map((t) => g(t));
  console.log("after map");
  for (const x of all) {
    await x;
  }
  const p = Promise.resolve(g("res"));
  console.log("after resolve");
  await p;
  const n = named("named");
  console.log("after named");
  await n;
  const kept = { v: g("field") };
  console.log("after field");
  await kept.v;
}
await main();
