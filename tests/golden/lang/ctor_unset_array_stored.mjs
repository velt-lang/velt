// The Node twin of tests/golden/lang/ctor_unset_array_stored.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
class K {
  b = [];
}
const k = new K();
function probe(x) {
  k.b = x.a;
  console.log(k.b, k);
  console.log(k.b[2]);
}
function dyn(x) {}
class H {
  a;
  constructor() {
    probe(this);
    this.a = [1];
  }
}
console.log("start");
dyn(new H());
console.log("not reached");
