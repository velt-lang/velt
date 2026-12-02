// The Node twin of tests/golden/lang/ctor_unset_array_count.velt (the same program without its
// types).
let held = [];
function keep(x) {
  held.push(x.a);
}
function copy(x) {
  return x.a;
}
function dyn(x) {}
class H {
  a;
  constructor() {
    keep(this);
    for (let i = 0; i < 100; i++) {
      dyn(copy(this));
    }
  }
}
const hs = [];
for (let i = 0; i < 3; i++) {
  const h = new H();
  dyn(h);
  hs.push(h);
}
for (const h of hs) {
  h.a = [1, 2];
}
held = held.slice(1);
console.log(held.length, held[0], hs[2].a);
