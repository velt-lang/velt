// The Node twin of tests/golden/lang/ctor_unset_array_returned.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function same(a) {
  return a;
}
function probe(x) {
  const r = same(x.a);
  let i = 3;
  console.log(r[i]);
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
