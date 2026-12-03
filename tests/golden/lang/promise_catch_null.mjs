// The Node twin of tests/golden/lang/promise_catch_null.velt; its .out is what Node 22 prints.
async function work(fail) {
  if (fail) throw new Error("w");
}

async function main() {
  const bad = Promise.reject(new Error("bad"));
  const d = await bad.catch(() => null);
  console.log(d === null, d);
  const good = Promise.resolve(5);
  console.log(await good.catch(() => null));
  const u = await bad.catch(() => undefined);
  console.log(u === undefined);
  const arr = Promise.reject(new Error("a"));
  const a = await arr.catch(() => null);
  console.log(a == null ? "none" : a.length);
  const full = Promise.resolve(["x", "y"]);
  const b = await full.catch(() => null);
  console.log(b == null ? "none" : b.length);
  const ns = Promise.reject(new Error("ns"));
  console.log(await ns.catch(() => null));
  console.log(await work(true).catch(() => null), await work(false).catch(() => null));
}

main();
