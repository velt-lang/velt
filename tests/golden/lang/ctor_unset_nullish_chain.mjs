// The Node twin of tests/golden/lang/ctor_unset_nullish_chain.velt; its .out is what Node 22 prints.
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
  const c = x.f ?? x.f ?? [6];
  console.log(c);
}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = [1];
  }
}
console.log("start");
const h = new H();
console.log("end");
