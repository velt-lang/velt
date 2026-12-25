// What a proxy's trap throws during a typed record operation leaves the function it is written
// in, whatever that is (#5424), and one with a narrower type of errors keeps the others' errors.

function pick (r, k) {
  return r[k];
}

class Holder {
  r;
  constructor(r) {
    this.r = r;
  }
  get a() {
    return this.r.a;
  }
}

async function later(r) {
  await Promise.resolve(0);
  return r.a;
}

function* each(r) {
  yield r.a;
}

function order(r) {
  const log = [];
  const k = () => {
    log.push("key");
    return "a";
  };
  const v = () => {
    log.push("value");
    return 1;
  };
  try {
    r[k()] = v();
  } catch (e) {
    log.push((e).message);
  }
  return log.join(" ");
}

function byA(x, y) {
  return (x.a ?? 0) - (y.a ?? 0);
}

async function main() {
  const p = new Proxy({ a: 1 }, {
    get(t, k) {
      throw new Error("get " + String(k));
    },
    set(t, k, v) {
      throw new Error("set " + String(k) + v);
    },
  });
  const r = p;
  const u = p;
  const d = p;
  try {
    console.log(pick(r, "x"));
  } catch (e) {
    console.log("generic", (e).message);
  }
  try {
    console.log(new Holder(r).a);
  } catch (e) {
    console.log("getter", (e).message);
  }
  try {
    console.log(await later(r));
  } catch (e) {
    console.log("async", (e).message);
  }
  try {
    for (const x of each(r)) {
      console.log(x);
    }
  } catch (e) {
    console.log("generator", (e).message);
  }
  try {
    console.log(u["s"]);
  } catch (e) {
    console.log("union", (e).message);
  }
  try {
    console.log(d["s"]);
  } catch (e) {
    console.log("any", (e).message);
  }
  try {
    console.log([1, 2].map((n) => r["m" + n]).length);
  } catch (e) {
    console.log("closure", (e).message);
  }
  let done = "";
  try {
    try {
      r.x ??= 3;
    } finally {
      done = "finally";
    }
  } catch (e) {
    console.log(done, (e).message);
  }
  console.log(order(r));
  // A comparator, whose type allows no error, keeps the errors above.
  const xs = [{ a: 3 }, { a: 2 }];
  xs.sort(byA);
  console.log(xs.map((x) => x.a).join());
}
main();
