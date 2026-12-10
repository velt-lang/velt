// The Node twin of tests/golden/lang/ctor_unset_box_nullish_nested.velt; its .out is what Node 22 prints.
let calls = 0;
function c() {
  calls++;
  return calls % 2 == 1;
}
function probe(x) {
  console.log((c() ? (c() ? [5] : x.f) : [5]) ?? [6], calls);
  console.log((!c() ? [5] : (!c() ? x.f : [5])) ?? [7], calls);
  console.log(x.f ?? (c() ? x.f : x.f) ?? [9], calls);
  console.log((c() ? (c() ? x.f : x.f) : x.f) ?? [1].map((q) => q + 7), calls);
  console.log((c() ? (c() ? x.f : x.f) : x.f) ?? [1].map((q) => q + 9), calls);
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
