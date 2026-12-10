// The Node twin of tests/golden/lang/ctor_unset_pass_compare.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s;
  }
}
function pick() {
  return Math.random() < 2;
}
function probe(x, w) {
  console.log(x.f === x.f);
}
function dyn(x) {}
class H {
  f;
  s;
  g;
  constructor() {
    probe(this, { h: this });
    this.f = [new Sq(1), 2];
    this.s = Symbol("s");
    this.g = [1];
  }
}
console.log("start");
dyn(new H());
console.log("end");
