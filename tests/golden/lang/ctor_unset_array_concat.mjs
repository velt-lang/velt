// The Node twin of tests/golden/lang/ctor_unset_array_concat.velt: Node prints `[ 1, undefined ]`
// and runs on, which a `number[]` can't hold, so Velt stops instead (its .out and .stderr).
function same(a) {
  return a;
}
function first(xs) {
  return xs[0];
}
function probe(x) {
  console.log([1].concat(x.a));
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
