// The Node twin of tests/golden/lang/ctor_unset_array_spread_arg_call.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function same(a) {
  return a;
}
function first(xs) {
  return xs[0];
}
function probe(x) {
  console.log(Math.max(...same(x.a)));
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
