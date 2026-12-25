// Integer members read through a view of an object and through a proxy.
class O { p: { a: i32; b: i32 } = { a: 0, b: 0 }; }
const o = new O();
const a: any = o;
const t = new Proxy<{ n: i32 }>({ n: 3 }, {});
a.p = { a: 1, b: 2, z: 3 };
let sum = 0;
for (let r = 0; r < 50000; r++) sum += o.p.a + o.p.b + t.n;
console.log(sum);
