// Node twin of tests/golden/lang/record_view_new_key.velt: the object sealed, as a Velt object
// type's value is (it takes no new keys).
function fill(r) {
  r["x"] = 10;
  r["z"] = 1;
}

function main() {
  const o = Object.seal({ x: 1, y: 2 });
  o.x = 5;
  console.log(o.x);
  fill(o);
  console.log("not reached");
}
main();
