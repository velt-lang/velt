// The Node twin of tests/golden/lang/ctor_unset_array_destructure_local.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function same(a) {
  return a;
}
function first(xs) {
  return xs[0];
}
function probe(x) {
  const l = x.a;
  const [p] = l;
  console.log(p);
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
