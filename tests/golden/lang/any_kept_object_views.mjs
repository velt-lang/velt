// In a program with typed proxies an object passed through `any` where another object type is
// needed is a view of it: its numbers are kept where a read reaches them (#5849).
class O {
  p = { n: 0 };
  d = { a: null };
}
const seen = new Proxy ({ m: 1 }, {});
console.log(seen.m);

const o = new O();
const a = o;
a.p = { n: 3, z: 1 };
console.log(o.p.n, { ...o.p }.n, JSON.stringify(a.p));

// A number no read reaches, replaced.
a.p = { n: 2.5, z: 1 };
o.p.n = 4;
console.log(o.p.n, JSON.stringify(a.p));
o.p.n += 1;
const { n } = o.p;
console.log(n);
a.d = { a: { b: 2.5 } };
console.log(o.d.a !== null);
a.d.a.b = 6;
console.log(o.d.a?.b);
