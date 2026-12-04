// The Node twin of tests/golden/lang/ctor_unset_interface_call.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
class Sq {
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s * this.s;
  }
}
function probe(a) {
  console.log(a.shape.area());
}
class H {
  shape;
  constructor() {
    probe(this);
    this.shape = new Sq(2);
  }
}
console.log("start");
new H();
console.log("not reached");
