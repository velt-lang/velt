// Node twin of tests/golden/lang/record_view_new_key.velt: the object sealed, as a Velt object
// type's value is (it takes no new keys).
function main() {
  const o = Object.seal({ x: 1, y: 2 });
  const r = o;
  r["x"] = 10;
  console.log(o.x);
  r["z"] = 1;
  console.log("not reached");
}
main();
