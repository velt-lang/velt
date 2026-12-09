// The Node twin of tests/golden/lang/ctor_unset_nullish_ternary.velt; its .out is what Node 22 prints.
let n = 0;
function cnt() {
  n++;
  return true;
}
function probe(x) {
  const c = (cnt() ? x.f : x.f) ?? [6];
  const d = (cnt() ? x.f : [5]) ?? [6];
  const e = (!cnt() ? x.f : [5]) ?? [6];
  console.log(c, d, e, n);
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
console.log("end");
