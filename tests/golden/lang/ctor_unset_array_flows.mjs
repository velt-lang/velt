// The Node twin of tests/golden/lang/ctor_unset_array_flows.velt (the same program without its
// types).
function same(a) {
  return a;
}
class K {
  b = [];
}
const ks = [];
const held = [];
function probe(x) {
  const l = x.a;
  const r = same(l);
  const k = new K();
  k.b = r;
  ks.push(k);
  held.push(x.a);
  console.log(l, r, k);
}
function dyn(x) {}
class H {
  a;
  constructor() {
    probe(this);
    this.a = [1];
  }
}
console.log("start");
const h = new H();
dyn(h);
console.log(h.a, ks[0], held[0], typeof held[0]);
