// Node twin of any_literal_this_proxy_target.velt.
function mk(n) {
  return { n: n, m() { return this.n * 100; } };
}
const a = mk(1);
const b = mk(3);
console.log(a.m.call(new Proxy(b, {})));
const p = new Proxy(a, { get(t, k, r) { return k === "m" ? Reflect.get(b, k, r) : Reflect.get(t, k, r); } });
console.log(p.m());
