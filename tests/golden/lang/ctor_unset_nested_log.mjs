// The Node twin of tests/golden/lang/ctor_unset_nested_log.velt (the same program without its
// types).
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
  area() {
    return this.s;
  }
}
function show(v) {
  console.log("show", v);
}
function probe(x, w) {
  console.log(w.h.f);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = [1, new Sq(1)];
  }
}
console.log("start");
dyn(new H());
console.log("end");
