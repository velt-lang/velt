// A generic method of a class called through `any`: its type parameters are `any`, as those of a
// generic function held as `any`.
class P {
  cache = new Map ();
  use (k, f) {
    const v = f();
    this.cache.set(k, v);
    return v;
  }
  async load (k, f) {
    const v = await f();
    this.cache.set(k, v);
    return v;
  }
  pair (a, b, ...rest) {
    return [a, b, rest.length];
  }
  or (x, d) {
    return x === undefined ? d : x;
  }
  each (xs, f) {
    let i = 0;
    for (const x of xs) {
      f(x, i++);
    }
    return xs.length;
  }
  fail (f) {
    throw new Error("no " + typeof f);
  }
  dflt (x, n = 2) {
    return String(x) + n;
  }
}
class Q {
  keys = [];
  put (k, t) {
    this.keys.push(k);
    return t;
  }
}
class R extends P {
  own (t) {
    return this.use("own", () => t);
  }
}
const r = new R();
console.log(r.use("a", () => 42), r.use("b", () => "s"), r.own(true));
console.log(r.pair(1, "x", 2, 3).join(), r.or(undefined, 5), r.or(6, 5));
const obj = { k: 1 };
console.log(r.use("o", () => obj) === obj, r.own(obj) === obj);
const seen = [];
console.log(
  r.each(["p", "q"], (x, i) => {
    seen.push(x + i);
  }),
  seen.join(),
);
console.log(r.dflt("d"), r.dflt("d", 3), r.dflt(4, undefined));
try {
  r.fail(() => 1);
} catch (e) {
  console.log((e).message);
}
const q = new Q ();
console.log(q.put("k", 3), q.put("l", "m"), q.keys.join());
async function main() {
  console.log(await r.load("c", async () => 42), await r.load("d", () => Promise.resolve("v")));
  try {
    await r.load("e", async () => {
      throw new Error("late");
    });
  } catch (e) {
    console.log((e).message);
  }
  console.log([...(r).cache.keys()].join());
}
main();
