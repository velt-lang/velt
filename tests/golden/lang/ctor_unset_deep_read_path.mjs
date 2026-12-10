// The Node twin of tests/golden/lang/ctor_unset_deep_read_path.velt; its .out is what Node 22 prints.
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
  console.log(w.h.f.a.b.s);
}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = { a: { b: new Sq(1) } };
  }
}
console.log("start");
const h = new H();
console.log("end");
