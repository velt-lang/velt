// A field a class only declares is there once the program assigns it, `undefined` too (Node's
// object has the key from then on), and keeps its place when assigned again; `delete` takes it
// away, and an assignment after that adds it last again.
class A {
  a = 1;
  b = 2;
  set(v) {
    this.d = v;
  }
}
class Counted {
  label = "c";
}
class Hooks {
  name = "h";
}
function maybe() {
  return undefined;
}
const x = new A();
x.d = undefined;
console.log(Object.keys(x).join(","), "d" in x, JSON.stringify(x));
console.log(x);
const y = new A();
y.d = 1;
y.d = undefined;
y.e = 2;
y.d = 3;
console.log(Object.keys(y).join(","), JSON.stringify(y));
const z = new A();
z.set(undefined);
console.log(Object.keys(z).join(","), "d" in z);
const w = new A();
Object.assign(w, { d: undefined });
console.log(Object.keys(w).join(","));
const s = { ...x };
const fk = [];
for (const k in x) {
  fk.push(k);
}
console.log(Object.keys(s).join(","), fk.join(","));
const v = new A();
v.e = 5;
v.d = 4;
delete v.e;
console.log(Object.keys(v).join(","), "e" in v, JSON.stringify(v));
v.e = 6;
console.log(Object.keys(v).join(","), JSON.stringify(v));
const u = new A();
console.log(Object.keys(u).join(","), "d" in u, JSON.stringify(u));
const c = new Counted();
c.count = maybe();
console.log("count" in c, Object.keys(c));
const h = new Hooks();
h.onEvent = undefined;
console.log("onEvent" in h, Object.keys(h));
const any = x;
console.log("d" in any, Reflect.has(any, "d"), Object.keys(any), Reflect.ownKeys(any));
// A declared field spread in generic code after an earlier source of the same key: the earlier
// value stays while the field is absent.
function over(t) {
  const o = { d: 5 };
  const s = { ...o, ...t };
  return JSON.stringify(s);
}
const t = new A();
const s1 = over(t);
t.d = 7;
console.log(s1, over(t));
