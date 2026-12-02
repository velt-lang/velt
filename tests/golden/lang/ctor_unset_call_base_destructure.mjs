// The Node twin of tests/golden/lang/ctor_unset_call_base_destructure.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s;
  }
}
function show(v) {
  console.log("show", v);
}
function getH(h) {
  return h;
}
function probe(x, w) {
  const { a } = getH(x).f;
  console.log(a);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = { a: new Sq(1), b: 2 };
  }
}
console.log("start");
dyn(new H());
console.log("end");
