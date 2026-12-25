// Record operations that may run a throwing trap (#5424), written where a function type allows no
// error: each compiles, and prints what Node prints when no trap throws.

const p = new Proxy({ a: 1, b: 2 }, {
  get(t, k) {
    if (k === "bad") {
      throw new Error("bad");
    }
    return t[k];
  },
  ownKeys(t) {
    if (t.zz) {
      throw new TypeError("zz");
    }
    return Reflect.ownKeys(t);
  },
});
const r = p;

class A {
  r;
  constructor(r) {
    this.r = r;
  }
  read(x) {
    return x.a + Object.values(x).length;
  }
  get total() {
    let s = 0;
    for (const k in this.r) {
      s += this.r[k];
    }
    return s;
  }
}

class B extends A {
           read(x) {
    return super.read(x) + 1;
  }
  toString() {
    return "B" + this.r.a;
  }
}

const rs = [new A(r), new B(r)];
console.log(rs.map((x) => x.read(r) + x.total).join());
console.log(`${new B(r)}`);
const xs = [{ a: 3 }, r, { a: 2 }];
xs.sort((x, y) => Object.values(x)[0] - Object.values(y)[0]);
xs.sort((x, y) => (x["a"] ?? 0) - (y["a"] ?? 0));
console.log(xs.map((x) => Object.entries(x).length).join());
const table = {
  keys: (x) => Object.keys(x).join(),
  spread: (x) => Object.keys({ ...x }).join(),
  json: (x) => JSON.stringify(x),
  del: (x) => {
    const c = { ...x };
    delete c.a;
    return Object.keys(c).join();
  },
};
for (const n in table) {
  console.log(n, table[n](r));
}

function apply (x, f) {
  return f(x);
}

console.log(
  apply(r, (x) => x.a),
  apply(r, (x) => "a" in x),
  apply(r, (x) => Object.hasOwn(x, "b")),
);
const m = new Map ([["r", r]]);
m.forEach((v, k) => console.log(k, v.a, v.b));

function throwsNothing() {
  try {
    return r.a;
  } catch (e) {
    return -1;
  }
}

const g = throwsNothing;
console.log(g());
new Promise ((res) => res(r.a)).then((n) => console.log("then", n + r.b));

function lit(o) {
  const { a = 5, z = 7, ...rest } = o;
  return a + z + Object.keys(rest).length;
}

console.log(lit(r), lit({}));
const opt = undefined;
console.log({ ...opt, a: 1 }, opt?.a);
