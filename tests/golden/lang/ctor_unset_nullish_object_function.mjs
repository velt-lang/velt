// The Node twin of tests/golden/lang/ctor_unset_nullish_object_function.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
function show(p) {
  console.log("show", p);
}
function getH(h) {
  return h;
}
function probe(x, w) {
  const c = x.f ?? { a: new Sq(9), b: [1].map((q) => q + 1)[0] };
  console.log(c.b);
}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = { a: new Sq(1), b: 2 };
  }
}
console.log("start");
const h = new H();
console.log("end");
