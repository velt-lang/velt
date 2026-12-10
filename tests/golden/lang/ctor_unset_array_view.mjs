// The Node twin of tests/golden/lang/ctor_unset_array_view.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
let got = [];
function probe(x) {
  got = x.a;
}
function dyn(x) {}
class H {
  a;
  constructor() {
    probe(this);
    this.a = [1];
  }
}
const empty = [];
const ev = empty;
console.log("start", ev.length);
dyn(new H());
console.log(got);
got[0] = 4;
