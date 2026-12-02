// The Node twin of tests/golden/lang/ctor_unset_await_field.velt; its .out is what Node 22 prints.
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
function getH(h) {
  return h;
}
async function aw(x) {
  const v = await x.f;
  console.log(v);
}
function probe(x, w) {
  const p = aw(x);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = Promise.resolve(1);
  }
}
console.log("start");
dyn(new H());
console.log("end");
