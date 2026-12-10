// The Node twin of tests/golden/lang/ctor_unset_nullish_object_function.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
let calls = 0;
function no() {
  calls++;
  return false;
}
function getH(h) {
  calls++;
  return h;
}
function probe(x, w, xs) {
  const c = getH(x).f ?? { a: new Sq(9), b: [1].map((q) => q + 1)[0] };
  console.log(c.b, c.a.s, calls);
  const d = xs[0].f ?? { a: new Sq(8), b: [2].map((q) => q * 10)[0] };
  console.log(d.b, d.a.s);
  const e = getH(w.h).f ?? { a: new Sq(7), b: ((q) => q + 3)(1) };
  console.log(e.b, calls);
  const k = x.f ?? { a: new Sq(6), b: [5].map((q) => q)[0] };
  console.log(k.b);
  console.log(x.f ?? x.f ?? { a: new Sq(5), b: [6].map((q) => q)[0] });
  const t = (calls > 100 ? w.h.f : x.f) ?? { a: new Sq(4), b: [7].map((q) => q)[0] };
  console.log(t.b);
  const u = (no() ? (no() ? x.f : x.f) : x.f) ?? { a: new Sq(3), b: [8].map((q) => q)[0] };
  console.log(u.b, calls);
  console.log(xs.length, x === xs[0]);
}
class H {
  f;
  constructor() {
    probe(this, { h: this }, [this]);
    this.f = { a: new Sq(1), b: 2 };
    probe(this, { h: this }, [this]);
  }
}
console.log("start");
const h = new H();
console.log("end", calls);
