// The Node twin of tests/golden/lang/ctor_unset_array_new_set.velt (the same program without its
// types).
function same(a) {
  return a;
}
function first(xs) {
  return xs[0];
}
function probe(x) {
  console.log(new Set(x.a).size);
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
console.log("end");
