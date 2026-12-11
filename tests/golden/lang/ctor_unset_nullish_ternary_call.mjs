// The Node twin of tests/golden/lang/ctor_unset_nullish_ternary_call.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
let calls = 0;
function getH(h) {
  calls++;
  return h;
}
function probe(x) {
  const c = (calls < 100 ? getH(x).f : x.f) ?? { a: new Sq(9), b: [1].map((q) => q + 1)[0] };
  console.log(c.b);
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = { a: new Sq(1), b: 2 };
  }
}
console.log("start");
const h = new H();
console.log("end", calls);
