// The Node twin of tests/golden/lang/ctor_unset_any_member.velt: its .out is what Node 22 prints;
// its stderr ends with the .stderr line.
function probe(a) {
  console.log(a.v.x);
}
class H { v; constructor() { probe(this); this.v = { x: 1 }; } }
console.log("start");
new H();
console.log("not reached");
