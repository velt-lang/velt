// The Node twin of tests/golden/lang/proxy_callable_nested_get.velt; its .out is what Node 22 prints.
const seen = [];
const fn = function (x) { return (this === undefined || this === null ? "-" : this.name) + x; };
const inner = new Proxy(fn, {
  get(t, k, r) {
    seen.push("in:" + String(k));
    return Reflect.get(t, k, r);
  },
});
const o = { name: "o" };
const plain = new Proxy(inner, {});
console.log(plain.call(o, 1), plain.apply(o, [2]));
const traced = new Proxy(inner, {
  apply(t, th, a) {
    return "outer " + a.join(",");
  },
});
console.log(traced.call(o, 4), traced.apply(o, [5]));
console.log(seen.join(","));
console.log(plain.bind(o)(3), traced.bind(o, 6)(7));
