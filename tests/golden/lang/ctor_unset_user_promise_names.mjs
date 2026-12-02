// The Node twin of tests/golden/lang/ctor_unset_user_promise_names.velt (the same program without its
// types).
function promiseThenCount(a) {
  return 1;
}
function promiseCatchAll(p, n) {
  return n;
}
function probe(x) {
  console.log(promiseThenCount(x.f));
  console.log(promiseCatchAll(x.p, 2));
}
function dyn(x) {}
class H {
  f;
  p;
  constructor() {
    probe(this);
    this.f = [1];
    this.p = Promise.resolve(1);
  }
}
console.log("start");
dyn(new H());
console.log("end");
