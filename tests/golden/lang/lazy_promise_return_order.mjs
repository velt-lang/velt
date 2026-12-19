// A plain function returning an async call's promise, through every way a caller can use it:
// the promise's first run stays where JavaScript has it (at the call), whether the caller
// awaits it at once, keeps it, or drops it.
async function work(t) {
  console.log(`start ${t}`);
  await null;
  console.log(`end ${t}`);
  return t;
}
async function fail(t) {
  console.log(`start ${t}`);
  await null;
  throw new Error(`bad ${t}`);
}
function wrap(t) {
  return work(t);
}
function twice(t) {
  return wrap(t);
}
function pick(t, again) {
  console.log(`pick ${t}`);
  if (again) {
    return twice(t);
  }
  return work(t);
}
function guarded(t) {
  try {
    return work(t);
  } finally {
    console.log(`finally ${t}`);
  }
}
function failing(t) {
  return fail(t);
}
const arrow = (t) => work(t);
class Loader {
  fn = work;
  load(t) {
    return work(t);
  }
  viaField(t) {
    return this.fn(t);
  }
}
class Lazy extends Loader {
  load(t) {
    return wrap(`sub ${t}`);
  }
}
async function main() {
  console.log(await wrap("awaited"));
  console.log(await twice("twice"));
  const kept = wrap("kept");
  console.log("after kept");
  await kept;
  void wrap("dropped");
  console.log("after dropped");
  await null;
  await null;
  console.log(await pick("a", true), await pick("b", false));
  const k2 = pick("c", true);
  console.log("after pick");
  await k2;
  const g = guarded("guarded");
  console.log("after guarded");
  await g;
  const all = ["m1", "m2"].map((t) => wrap(t));
  console.log("after map");
  for (const x of all) {
    await x;
  }
  const r = Promise.resolve(wrap("res"));
  console.log("after resolve");
  await r;
  const f = { v: wrap("field") };
  console.log("after field");
  await f.v;
  const both = await Promise.all([wrap("all1"), twice("all2")]);
  console.log(both.join(","));
  const a = arrow("arrow");
  console.log("after arrow");
  await a;
  const loaders = [new Loader(), new Lazy()];
  for (const l of loaders) {
    const p = l.load("m");
    console.log("after load");
    console.log(await p);
  }
  console.log(await loaders[0].viaField("vf"));
  const x = wrap("any");
  console.log("after any");
  await x;
  try {
    await failing("f1");
  } catch (e) {
    console.log(`caught ${e.message}`);
  }
  const fp = failing("f2");
  console.log("after failing");
  try {
    await fp;
  } catch (e) {
    console.log(`caught ${e.message}`);
  }
}
await main();
