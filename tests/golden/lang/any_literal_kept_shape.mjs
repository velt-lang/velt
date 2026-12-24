function bump(p) { p.id++; }
class K {
    put(p) { p.id += 10; }
}
const open = {};
open.w = 1;
const m = { id: 1 };
const f = bump;
f(m);
const k = new K();
k.put(m);
console.log(m.id, open);
const o = { inner: { v: 1 } };
const t = o;
t.inner.v = 5;
console.log(o.inner.v);
const g = m;
const list = [m];
list[0].id = 0;
console.log(m.id);
const mp = new Map();
mp.set("a", m);
mp.get("a").id = 77;
console.log(m.id);
const s = { area: () => 4 };
console.log(s.area());
const u = m;
if (typeof u !== "string")
    u.id = 3;
console.log(m.id);
export {};
