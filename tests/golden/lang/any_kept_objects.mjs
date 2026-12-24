// The members of an object passed through `any` where an object type with integers is needed keep
// their numbers when the types hold them, wherever the object is (#5849).
class O {
  p = { n: 0 };
  q = [];
  d = { a: null };
  u = "";
  w = { n: 0 };
  r = {};
  t = [{ n: 0 }, 0];
  x = { xs: [], r: {} };
  l = null;
}





const o = new O();
const a = o;
a.p = { n: 7, more: 1 };
console.log(o.p.n);
a.p = { n: -2147483648 };
console.log(o.p.n);
a.q = [{ n: 1 }, { n: 2, z: 0 }];
a.q.push({ n: 3, z: 0 });
console.log(o.q.map((e) => e.n).join());
a.d = { a: { b: 3, s: "x", c: 1 }, k: 255 };
console.log(o.d.a?.b, o.d.a?.s, o.d.k);
a.d = { a: null };
console.log(o.d.a, o.d.k);
a.u = { n: "s", z: 1 };
console.log(typeof o.u === "string" ? "text" : o.u.n);
a.u = { n: 4, z: 1 };
console.log(typeof o.u === "string" ? "text" : o.u.n);
a.w = { n: 2.5, z: 1 };
console.log(o.w.n);
a.r = { a: { n: 5, z: 1 }, b: { n: 6 } };
console.log(o.r["a"].n, o.r["b"].n);
a.t = [{ n: 6, z: 1 }, 1];
console.log(o.t[0].n, o.t[1]);
a.x = { xs: [1, 2], r: { k: 255 }, z: 1 };
console.log(o.x.xs.join(), o.x.r["k"]);
const ring = { n: 9007199254740991, next: null, z: 1 };
ring.next = ring;
a.l = ring;
console.log(o.l?.next?.next?.n);

// As arguments.
const f = (z, ...more) => z.n + more.length;
console.log(f({ n: 8, z: 1 }, { n: 1 }, { n: 255, z: 1 }));

// A member that doesn't fit and that the type hasn't.
a.p = { n: 1, z: 2.5 };
console.log(o.p.n);

// An element no read reaches.
a.q = [{ n: 1 }, { n: 2.5 }];
console.log(o.q[0].n, o.q.length);

// A cast truncates: its number is not asked here, only that the program goes on.
const c = { n: 2.5, z: 1 };
console.log(c !== null);
