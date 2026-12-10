// The Node twin of tests/golden/lang/ctor_unset_pass_optional_rest.velt; its .out is what Node 22 prints.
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
function optTake(p) {}
function restTake(...ps) {}
function probe(x, w) {
  optTake(x.f);
  restTake(x.s);
  console.log("s");
}
function dyn(x) {}
class H {
  f;
  s;
  g;
  constructor() {
    probe(this, { h: this });
    this.f = Promise.resolve(1);
    this.s = Symbol("s");
    this.g = [1];
  }
}
console.log("start");
dyn(new H());
console.log("end");
