// The Node twin of tests/golden/lang/ctor_unset_nullish_object.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
function mk() {
  return { a: new Sq(7), b: 7 };
}
function probe(x, w) {
  const c = x.f ?? { a: new Sq(9), b: 9 };
  console.log(c.b);
  const d = x.f ?? mk();
  console.log(d.b);
}
function dyn(x) {}
class H {
  f;
  constructor() {
    probe(this, { h: this });
    this.f = { a: new Sq(1), b: 2 };
  }
}
console.log("start");
dyn(new H());
console.log("end");
