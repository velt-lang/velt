// The Node twin of tests/golden/lang/ctor_unset_function_any_call.velt: its .out is what Node 22
// prints; its stderr ends with the .stderr line.
function probe(a) {
  const d = a;
  d.fn();
}
class H { fn; constructor() { probe(this); this.fn = () => 1; } }
console.log("start");
new H();
console.log("not reached");
