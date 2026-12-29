// See the .velt.

class V1 {
  constructor(n) {
    this.n = n;
  }
}
class V2 {
  constructor(n) {
    this.n = n;
  }
}
class V3 {
  constructor(n) {
    this.n = n;
  }
}
class V4 {
  constructor(n) {
    this.n = n;
  }
}
class V5 {
  constructor(n) {
    this.n = n;
  }
}
class V6 {
  constructor(n) {
    this.n = n;
  }
}
class V7 {
  constructor(n) {
    this.n = n;
  }
}
class V8 {
  constructor(n) {
    this.n = n;
  }
}
class V9 {
  constructor(n) {
    this.n = n;
  }
}
class V10 {
  constructor(n) {
    this.n = n;
  }
}
class V11 {
  constructor(n) {
    this.n = n;
  }
}
class V12 {
  constructor(n) {
    this.n = n;
  }
}
class V13 {
  constructor(n) {
    this.n = n;
  }
}
class V14 {
  constructor(n) {
    this.n = n;
  }
}
class V15 {
  constructor(n) {
    this.n = n;
  }
}
class V16 {
  constructor(n) {
    this.n = n;
  }
}
class V17 {
  constructor(n) {
    this.n = n;
  }
}
class V18 {
  constructor(n) {
    this.n = n;
  }
}
class V19 {
  constructor(n) {
    this.n = n;
  }
}
class V20 {
  constructor(n) {
    this.n = n;
  }
}
class V21 {
  constructor(n) {
    this.n = n;
  }
}
class V22 {
  constructor(n) {
    this.n = n;
  }
}
class V23 {
  constructor(n) {
    this.n = n;
  }
}
class V24 {
  constructor(n) {
    this.n = n;
  }
}

async function show(name, p) {
  try {
    console.log(name, (await p).n);
  } catch (e) {
    console.log(name, "rejected", e instanceof Error ? e.message : e);
  }
}

function check(n) {
  if (n > 2) {
    throw new RangeError("deep");
  }
  return n;
}

function made(n, make) {
  return new Promise((ok) => ok(make(n)));
}

function give(w) {
  w.reject(new Error("generic"));
}

function run(x, f) {
  f(x);
}

class Deferred {
  r = Promise.withResolvers();
}

async function main() {
  // By an executor that takes no `reject`.
  await show("resolves", new Promise((ok) => ok(new V1(1))));
  await show("throws", new Promise((ok) => {
    if (process.argv.length > 0) {
      throw new Error("x");
    }
    ok(new V2(1));
  }));
  await show("without parameters", new Promise(() => {
    throw new RangeError("none");
  }));
  await show("deep", new Promise((ok) => ok(new V4(check(3)))));
  await show("by a type parameter", made(3, (n) => new V5(check(n))));
  await show("a value", new Promise((ok) => {
    const v = 5;
    if (process.argv.length > 0) {
      throw v;
    }
    ok(new V6(1));
  }));
  await show("takes a reject", new Promise((_, no) => no(new Error("no"))));

  await show("reads no reject", new Promise((ok, no) => ok(new V23(23))));
  await show("a rest parameter", new Promise((...both) => both[1](new Error("both"))));

  // By the `reject` of an object with settlers.
  const resolved = Promise.withResolvers();
  resolved.resolve(new V8(8));
  await show("resolved", resolved.promise);
  const read = Promise.withResolvers();
  read.reject(new Error("read"));
  await show("read", read.promise);
  const { promise, reject } = Promise.withResolvers();
  reject(3);
  await show("taken apart", promise);
  const { promise: kept, ...rest } = Promise.withResolvers();
  rest.reject(4);
  await show("rest", kept);
  const d = new Deferred();
  d.r.reject(new Error("field"));
  await show("field", d.r.promise);
  const a = Promise.withResolvers();
  a.reject("a");
  await show("any", a.promise);
  const list = [];
  for (let i = 0; i < 2; i++) {
    list.push(Promise.withResolvers());
  }
  for (const w of list) {
    w.reject(new Error("list"));
  }
  await show("list 0", list[0].promise);
  await show("list 1", list[1].promise);
  const seen = Promise.withResolvers();
  const x = seen;
  x.reject(new Error("interface"));
  await show("interface", seen.promise);
  const typed = Promise.withResolvers();
  const y = typed;
  y.reject(new Error("type"));
  await show("another type", typed.promise);
  const generic = Promise.withResolvers();
  give(generic);
  await show("generic", generic.promise);
  const called = Promise.withResolvers();
  run(called, (w) => w.reject(new Error("callback")));
  await show("callback", called.promise);
  const spread = { ...Promise.withResolvers(), k: 1 };
  spread.reject(new Error("spread"));
  await show("spread", spread.promise);
  const inPattern = Promise.withResolvers();
  [inPattern].forEach(({ reject }) => reject(new Error("pattern")));
  await show("a parameter's pattern", inPattern.promise);

  // Nobody settles the first, whose settlers are gone; the race goes on without it.
  const gone = new Promise((ok) => {});
  const other = new Promise((ok) => setTimeout(() => ok(new V21(21)), 1));
  await show("beside one never settled", Promise.race([gone, other]));
  await show("reaction throws", new Promise((ok) => ok(new V1(1))).then((v) => {
    if (v.n > 0) {
      throw new Error("then");
    }
    return new V22(1);
  }));
}

await main();
