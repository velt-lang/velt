// The Node twin of tests/golden/lang/ctor_unset_array_write.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function probe(x) {
  x.a[0] = 5;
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
