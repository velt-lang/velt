// The Node twin of tests/golden/lang/ctor_unset_array_soft.velt (the same program without its
// types).
function show(v) {
  console.log("show", v);
}
class Sq {
  s = 1;
}
function probe(x) {
  console.log(x.a);
  show(x.a);
  show(x.t);
  console.log("passed");
}
function dyn(x) {}
class H {
  a;
  t;
  constructor() {
    probe(this);
    this.a = [1];
    this.t = [new Sq(), 2];
  }
}
console.log("start");
const h = new H();
dyn(h);
console.log(h.a.length, h.t[1]);
