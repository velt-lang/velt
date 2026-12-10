// The Node twin of tests/golden/lang/ctor_unset_array_count.velt (the same program without its
// types).
let held = [];
function keep(x) {
  held.push(x.a);
  x.a = [5];
}
function dyn(x) {}
class H {
  a;
  constructor() {
    keep(this);
    this.a = [9];
  }
}
for (let i = 0; i < 3; i++) {
  dyn(new H());
}
console.log(held.length, held[0]);
