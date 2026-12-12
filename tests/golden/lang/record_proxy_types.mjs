// Node twin of record_proxy_types.velt.
const log = [];
const h = {
  get(t, k) {
    log.push(String(k));
    return t[k];
  },
};
const a = new Proxy({ a: 1, b: 2 }, h);

function f(x) {
  return typeof x === "object" ? x.a : x;
}

console.log(f(a), f("s"));

const u = a;
console.log(Array.isArray(u), (u).b);

const p = a;
console.log(p.a);
const r = p;
console.log(r.b, (r) === (p));
r.a = 9;
console.log(p.a);

const raw = { props: a };
const c = raw;
console.log(c.props.a, c.props === c.props, Object.keys(c.props));
const list = [a, a];
console.log(list[0].a, list[0] === list[1]);
const m = new Map                             ();
m.set("x", a);
console.log(m.get("x")?.b);

class Box {
  r;
  constructor(r) {
    this.r = r;
  }
  get a() {
    return this.r.a;
  }
}

const bx = new Box(a);
console.log(bx.a);
const pb = new Proxy(bx, h);
console.log(pb.r.b);
const { a: aa = 5, zz = 6 } = r;
console.log(aa, zz);
console.log(Object.fromEntries(Object.entries(r)));
for (const [k, v] of Object.entries(r)) {
  console.log(k, v);
}
console.log(Reflect.ownKeys(r), Reflect.has(r, "a"), Reflect.get(r, "b"));
console.log(String(Object.keys(r)), "a" in r);
let s = 0;
for (let i = 0; i < 1000; i++) {
  const q = new Proxy({ i }, h);
  s += q.i;
}
console.log(s);
const inner = new Proxy({}, {
  get(t, k) {
    return new Proxy({ k: String(k) }, {});
  },
});
console.log(inner.foo.k, (inner.bar).k);

async function go(x) {
  await Promise.resolve();
  return x.a;
}

go(r).then((v) => console.log("async", v));

function gen                               (x) {
  return Object.keys(x);
}

console.log(gen(r), gen                     (a));
console.log(log.length > 10);
