// The Node twin of tests/golden/lang/ctor_unset_array_optional_chain.velt; its .out is what Node 22 prints.
class K {
  b;
  constructor(b) {
    this.b = b;
  }
}
function probe(x) {
  const k = new K(x.f);
  const l = x.f;
  console.log("before", k.b === undefined);
  console.log(l?.length);
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = [1];
  }
}
console.log("start");
new H();
console.log("end");
