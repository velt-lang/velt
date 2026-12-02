// The Node twin of tests/golden/lang/ctor_unset_array_length.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function probe(x) {
  console.log(x.a.length);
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
