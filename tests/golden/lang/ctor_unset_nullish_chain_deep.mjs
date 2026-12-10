// The Node twin of tests/golden/lang/ctor_unset_nullish_chain_deep.velt; its .out is what Node 22 prints.
let n = 0;
function cnt() {
  n++;
  return true;
}
function probe(x) {
  const c = x.f ?? x.f ?? x.f ?? [6];
  console.log(c);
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
