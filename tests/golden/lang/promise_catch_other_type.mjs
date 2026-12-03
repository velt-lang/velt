// The Node twin of tests/golden/lang/promise_catch_other_type.velt; its .out is what Node 22 prints.
class Box {
  n;
  constructor(n) {
    this.n = n;
  }
}

class Failed extends Error {}

async function fail(message) {
  throw new Failed(message);
}

async function work(fail) {
  if (fail) throw new Error("w");
}

async function gen(p, d) {
  return p.catch(() => d);
}

async function main() {
  const one = Promise.reject(new Error("c"));
  const c = await one.then((v) => [v]).catch((e) => []);
  console.log(c.length);
  const strs = await Promise.resolve([1]).catch(() => []);
  console.log(strs);
  const p = Promise.resolve(4);
  const s = await p.catch(() => "s");
  console.log(typeof s, s);
  const q = Promise.reject(new Error("q"));
  const m = await q.catch((e) => (e).message);
  console.log(typeof m, m);
  const bad = Promise.reject(new Error("bad"));
  const good = Promise.resolve(7);
  const a = await good.catch(() => new Box(1));
  console.log(typeof a, a instanceof Box);
  const b = await bad.catch(() => new Box(2));
  console.log(typeof b, b instanceof Box ? b.n : b);
  const t = await bad.catch((e) => (e).message).then((v) => typeof v);
  console.log(t);
  const e = await good.catch(() => undefined);
  console.log(e);
  const f = await bad.catch(() => false).catch(() => "never");
  console.log(f);
  let out = "";
  for (let i = 0; i < 3; i++) {
    const r = i % 2 == 0 ? Promise.resolve(i) : Promise.reject(new Error("e" + i));
    const v = await r.catch((err) => (err).message);
    out += typeof v + ":" + v + " ";
  }
  console.log(out);
  const g = await bad.catch(() => { throw new Error("again"); }).catch((x) => (x).message);
  console.log(g);
  bad.catch(() => "dropped");
  work(true).catch(() => "dropped");
  const h = await Promise.all([bad.catch(() => "s"), good.catch(() => 0)]);
  console.log(h);
  const z = await fail("x").catch(() => 0);
  const w1 = await work(true).catch(() => "s");
  console.log(typeof w1, w1);
  const w2 = await work(false).catch(() => "s");
  console.log(typeof w2, w2);
  console.log(typeof z, z);
  const r = Promise.reject(new Error("z"));
  console.log(await gen(Promise.resolve(3), "d"), await gen(r, "d"));
}

main();
