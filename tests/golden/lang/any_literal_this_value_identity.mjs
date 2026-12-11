// Node twin of any_literal_this_value_identity.velt.
const o = { n: 1, m(x, y) { return this.n + x + y; } };
console.log(o.m === o.m);
console.log(Reflect.get(o, "m", o) === o.m);
const s = new Set();
s.add(o.m);
console.log(s.has(o.m), s.size);
s.add(o.m);
console.log(s.size);
const o2 = { n: 1, m(x, y) { return this.n + x + y; } };
console.log(o.m === o2.m);
console.log(o.m.length, o.m.name);
