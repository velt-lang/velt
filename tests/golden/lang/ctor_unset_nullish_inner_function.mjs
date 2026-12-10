// The Node twin of tests/golden/lang/ctor_unset_nullish_inner_function.velt; its .out is what Node 22 prints.
let calls = 0;
function c() {
  calls++;
  return true;
}
function probe(x) {
  console.log(x.f ?? (c() ? x.f : x.f) ?? [1].map((q) => q + 5));
}
class H {
  f;
  constructor() {
    probe(this);
    this.f = [1];
  }
}
console.log("start");
const h = new H();
console.log("end", calls);
