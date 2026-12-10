// The Node twin of tests/golden/lang/ctor_unset_object_unset_destructure.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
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
function probe(x) {
  const { a } = x.f;
  console.log(a);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = { a: new Sq(1) };
  }
}
console.log("start");
dyn(new H());
console.log("not reached");
