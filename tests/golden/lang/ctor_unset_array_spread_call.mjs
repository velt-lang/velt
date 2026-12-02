// The Node twin of tests/golden/lang/ctor_unset_array_spread_call.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function get(x) {
  return x.a;
}
function probe(x) {
  console.log([...get(x)]);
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
