// The Node twin of tests/golden/lang/define_property_any_cast_added.velt (the same program
// without its types).
function cast(x) {
  return x;
}

function main() {
  const o = { a: 1 };
  Object.defineProperty(o, "m", { value: 42 });
  const f = cast(o);
  const d = o;
  console.log(d.a);
  console.log(f.a, f.m);
}
main();
