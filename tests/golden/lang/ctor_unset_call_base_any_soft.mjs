// The Node twin of tests/golden/lang/ctor_unset_call_base_any_soft.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
function show(p) {
  console.log("show", p);
}
function getH(h) {
  return h;
}
function probe(x, w) {
  show(getH(x).p);
  const c = getH(x).s;
  console.log(c === undefined);
}
class H {
  p;
  s;
  constructor() {
    probe(this, { h: this });
    this.p = Promise.resolve(1);
    this.s = Symbol("s");
  }
}
console.log("start");
const h = new H();
console.log("end");
