// Node twin of record_proxy_values.velt.
const dflt = (p) => [1];
const so = { _children: 1, default: dflt };
const slots =
  new Proxy(so, {
    get(t, k) {
      if (k in t) {
        return t[k];
      }
      const f = (p) => [k, p];
      return f;
    },
  });
console.log(slots.default(), slots.foo(2), slots["bar"]());
const n = new Proxy({ a: 1, b: 2 }, {
  get(t, k) {
    return typeof k === "string" ? (t[k] ?? 0) * 10 : undefined;
  },
});
console.log(n.a + n.b, n.zz, Object.keys(n), Object.values(n), { ...n }, JSON.stringify(n));
n.c = 3;
console.log(n.c, "c" in n, Object.entries(n));
delete n.a;
console.log(Object.keys(n).length);
for (const k in n) {
  console.log(k, n[k]);
}
const st = new Proxy({}, {
  get(_t, k) {
    return "<" + String(k) + ">";
  },
});
console.log(st.x, st["y z"], `${st.q}`.length);
const { x, y } = st;
console.log(x, y);
const opt = new Proxy(
  {},
  {
    get(_t, k) {
      return k === "a" ? 1 : undefined;
    },
  },
);
console.log(opt.a, opt.b);
const un = new Proxy({}, {
  get(_t, k) {
    return k === "a" ? 1 : "s";
  },
});
console.log(un.a, un.b);
