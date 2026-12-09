// The Node twin of tests/golden/lang/ctor_unset_array_string.velt (the same program without its
// types).
function same(a) {
  return a;
}
function probe(x) {
  const l = x.a;
  console.log(`${x.a}|${l}|${same(x.a)}`);
  console.log("v=" + x.a, "v=" + l);
  console.log(String(x.a), String(same(l)));
  console.log(`${[[1], x.a]}`);
  console.log([l, l].join("-"), [[7], x.a].join());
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
dyn(new H());
console.log("end");
