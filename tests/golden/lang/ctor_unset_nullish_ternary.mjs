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
  console.log(x.f ?? (cnt() ? x.f : x.f) ?? [7], (cnt() ? x.f : x.f) ?? x.f ?? [8], n);
  const q = (cnt() ? (cnt() ? x.f : [5]) : x.f) ?? [9];
  console.log(q, (true ? (cnt() ? x.f : x.f) : x.f) ?? [10], n);
  const o = x.o ?? (cnt() ? x.o : x.o) ?? { a: [11] };
  const p = (cnt() ? (cnt() ? x.o : x.o) : x.o) ?? { a: [12] };
  console.log(o, p, n);
  const r = (cnt() ? [5] : (cnt() ? x.f : [5])) ?? [13];
  console.log(r, (!cnt() ? [5] : (cnt() ? x.f : [5])) ?? [14], n);
}
class H {
  f;
  o;
  constructor() {
    probe(this);
    this.f = [1];
    this.o = { a: [2] };
    probe(this);
  }
}
console.log("start");
const h = new H();
console.log("end");
