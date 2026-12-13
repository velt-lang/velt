// The Node twin of tests/golden/lang/generic_iface_const_shape.velt (the same program
// without its types).
function make(v) {
  return { value: v };
}

const b = make("s");
let bl = make("let");
const n = make(1);
const list = make([1, 2]);
const nested = make(make("in"));
const w = { value: "w" };
const wl = { value: [3] };

function main() {
  console.log(b.value, w.value);
  bl = make("again");
  console.log(bl.value, n.value);
  console.log(list.value.join(","), wl.value.join(","));
  console.log(nested.value.value);
  const copy = b;
  console.log(copy.value);
}

main();
