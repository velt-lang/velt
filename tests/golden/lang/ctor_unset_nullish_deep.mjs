// The Node twin of tests/golden/lang/ctor_unset_nullish_deep.velt; its .out is what Node 22 prints.
class Sq {
  s;
  constructor(s) {
    this.s = s;
  }
}
let calls = 0;
function c() {
  calls++;
  return calls % 2 == 1;
}
function probe(x, w) {
  console.log(x.f ?? x.f ?? x.f ?? [6]);
  console.log(x.f ?? x.f ?? x.f ?? x.f ?? [7]);
  console.log(w.h.f ?? x.f ?? w.h.f ?? [8]);
  console.log((c() ? x.f : x.f) ?? [6]);
  console.log((c() ? x.f : [5]) ?? [6]);
  console.log((c() ? [5] : x.f) ?? [6]);
  console.log((c() ? x.f : x.f) ?? x.f ?? [9]);
  console.log(x.f ?? (c() ? x.f : x.f) ?? [10]);
  console.log((c() ? (c() ? x.f : [1]) : x.f) ?? [11]);
  console.log(x.t ?? x.t ?? x.t ?? [new Sq(3), 4]);
  console.log((c() ? x.t : x.t) ?? [new Sq(5), 6]);
  console.log("calls", calls);
}
class H {
  f;
  t;
  constructor() {
    probe(this, { h: this });
    this.f = [1, 2];
    this.t = [new Sq(1), 2];
  }
}
console.log("start");
const h = new H();
console.log(h.f ?? h.f ?? h.f ?? [6]);
console.log((c() ? h.f : [5]) ?? [6]);
console.log("end", calls);
