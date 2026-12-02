// The Node twin of tests/golden/lang/ctor_unset_tuple_destructure.velt (the same program without
// its types).
function keep(h) {}
function dyn(x) {}
class H {
  f;
  constructor() {
    keep(this);
    this.f = [1, "a"];
  }
}
const h = new H();
dyn(h);
const { f } = h;
console.log(f[0], f[1]);
const [n, s] = h.f;
console.log(n, s);
