class Store {
  get() { return this.raw(); }
  get label() { return "store"; }
  add(a, b = 2) { return a + b; }
  all(...xs) { return xs.length; }
  fail() { throw new RangeError("from the default"); }
  async later() { await null; return `later ${this.raw()}`; }
  own() { return "the interface's"; }
}
class S extends Store {
  n = 1;
  raw() { return this.n; }
  own() { return "the class's"; }
}
class Sub extends S { raw() { return 10; } }
class Pair extends Store {
  constructor(v) { super(); this.v = v; }
  raw() { return this.v; }
}
const s = new S();
console.log(s.get(), s.label, s.own());
console.log(s.add(1), s.add(1, 5), s.all(1, 2, 3));
s.n = 4;
console.log(s.get());
try { s.fail(); } catch (e) { console.log(e.name, e.message); }
console.log(await s.later());
const sub = new Sub();
console.log(sub.get(), sub.label, sub.own());
const p = new Pair("text");
console.log(p.get(), await p.later());
for (const m of [new S(), new Sub(), new Pair([1, 2])]) console.log(m.get());
console.log("get" in s, "label" in s, "none" in s, Object.keys(s));
