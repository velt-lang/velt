// The Node twin of tests/golden/lang/proxy_callable_bound.velt; its .out is what Node 22 prints.
const tp = new Proxy((...xs) => xs.length, {
  apply(t, th, a) {
    return "T " + a.join(",");
  },
});
console.log(tp.bind(null, 1).bind(null, 2)(3));
console.log(tp.bind(null, 1).call(null, 2));
console.log(tp.bind(null, 1).apply(null, [3]));
const o = { name: "o" };
const tq = new Proxy(function (...xs) { return xs.length; }, {
  apply(t, th, a) {
    return "T " + (th === undefined || th === null ? "-" : th.name) + " " + a.join(",");
  },
});
const b = tq.bind(o, 1);
console.log(typeof b, b(2), b.call(null, 3), b.apply(null, [4, 5]));
const bb = b.bind(null, 6);
console.log(bb(7), bb.bind(null, 8)(9));
const plain = new Proxy(function (...xs) { return (this === undefined ? "-" : this.name) + " " + xs.join(","); }, {});
const pb = plain.bind(o, 1);
console.log(pb(2), pb.call(null, 3));
