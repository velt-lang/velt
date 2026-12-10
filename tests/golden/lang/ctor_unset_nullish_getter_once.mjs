// The Node twin of tests/golden/lang/ctor_unset_nullish_getter_once.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
let n = 0;
function getH(h) {
  n++;
  return h;
}
class W {
  hh;
  constructor(h) {
    this.hh = h;
  }
  get h() {
    n++;
    return this.hh;
  }
}
function probe(x, gw) {
  console.log(gw.h.f ?? [6], n);
  console.log(gw.h.f ?? gw.h.f ?? [6], n);
  console.log(getH(x).f ?? getH(x).f ?? [9], n);
  console.log(getH(x).t ?? [new Sq(1), 1], n);
  console.log(gw.h.o ?? { a: new Sq(2), b: 2 }, n);
  const g = gw.h.f ?? [1].map((q) => q + 5);
  console.log(g, n);
  const k = getH(x).o ?? { a: new Sq(3), b: [1].map((q) => q)[0] };
  console.log(k.b, n);
  console.log(typeof getH(x).t === "undefined", typeof gw.h.o, n);
}
class H {
  f;
  t;
  o;
  constructor() {
    probe(this, new W(this));
    this.f = [1, 2];
    this.t = [new Sq(9), 2];
    this.o = { a: new Sq(9), b: 2 };
    probe(this, new W(this));
  }
}
console.log("start");
const h = new H();
console.log("end", n);
