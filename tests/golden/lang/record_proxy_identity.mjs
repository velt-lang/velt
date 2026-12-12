// Node twin of record_proxy_identity.velt.
const raw = { a: 1, n: { z: 1 } };
const p = new Proxy(raw, {});
const q = new Proxy(raw, {});
const pa = p;
const pr = pa;
console.log(p === pr, p === q, p === raw, pa === p);
const m = new Map             ();
m.set(p, 1);
console.log(m.get(pr), m.get(q));
const w = new WeakMap                ();
w.set(p, "w");
console.log(w.get(pr), w.has(raw));
const s = new Set                     ([p, pr, q]);
console.log(s.size);

const hh = { r: p };
hh.o = q;
console.log(hh.r === p, hh.o === q, hh.o .a);
p.a = 10;
console.log(raw.a, q.a, hh.r.a);
const arr = [p, q, raw];
console.log(arr.indexOf(q), arr.includes(p));

function id   (x) {
  return x;
}

console.log(id(p) === p, id(p).n.z);
let nn = p;
if (nn) {
  console.log(nn.a);
}
nn = null;
console.log(nn);

function f(r) {
  return r?.a;
}

console.log(f(p), f(undefined));
console.log(typeof p, Array.isArray(p));
console.log(p);
console.log(Object.keys(p).length, Object.entries(p).map(([k, v]) => k + typeof v));
const u = p;
if (typeof u === "object" && u !== null) {
  console.log("a" in u, (u).a);
}
p.n.z = 5;
console.log(raw.n.z);
