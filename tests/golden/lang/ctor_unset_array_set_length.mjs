// The Node twin of tests/golden/lang/ctor_unset_array_set_length.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function same(a) {
  return a;
}
function first(xs) {
  return xs[0];
}
function probe(x) {
  x.a.length = 0;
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
