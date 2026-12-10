// The Node twin of tests/golden/lang/ctor_unset_nullish.velt; its .out is what Node 22 prints.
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
  const c = x.g ?? [7];
  console.log(c);
  const t = x.f ?? [new Sq(9), 9];
  console.log(t[1]);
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
