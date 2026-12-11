// The Node twin of tests/golden/lang/ctor_unset_iface_array_write.velt: its .out is what Node 22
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
  x.f[0] = new Sq(2);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = [new Sq(1)];
  }
}
console.log("start");
dyn(new H());
console.log("not reached");
