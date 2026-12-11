// The Node twin of tests/golden/lang/ctor_unset_element_on_the_way.velt; its .out is what Node 22 prints.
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
  x.f[0].s = 5;
}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = [new Sq(1)];
  }
}
console.log("start");
const h = new H();
console.log("end");
