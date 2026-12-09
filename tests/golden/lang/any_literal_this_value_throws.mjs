// Node twin of any_literal_this_value_throws.velt.
class Boom extends Error {}
const o = { n: 1, m(x) { if (x > 1) { throw new Boom("b" + this.n); } return this.n + x; } };
try {
  o.m.call(o, 5);
} catch (e) {
  console.log("caught call", e.message);
}
const p = new Proxy(o, { get(t, k, r) { return Reflect.get(t, k, r); } });
try {
  p.m(5);
} catch (e) {
  console.log("caught proxy", e.message);
}
console.log(o.m.call(o, 1));
