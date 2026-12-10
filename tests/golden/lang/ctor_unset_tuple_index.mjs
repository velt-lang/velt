// The Node twin of tests/golden/lang/ctor_unset_tuple_index.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
class Sq {
  constructor(s) {
    this.s = s;
  }
}
function probe(x) {
  console.log(x.f[1]);
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = [new Sq(1), 2];
  }
}
console.log("start");
new H();
console.log("not reached");
