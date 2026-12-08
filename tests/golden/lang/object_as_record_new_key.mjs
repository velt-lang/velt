// Node twin of tests/golden/lang/object_as_record_new_key.velt: the object sealed, as a Velt
// object type's value is.
function put(r, k, v) {
  r[k] = v;
}
function drop(r, k) {
  delete r[k];
}
function main() {
  const state = Object.seal({ checked: true, n: 1 });
  const r = state;
  r["n"] = 2;
  r["checked"] = false;
  console.log(state.n, state.checked, r["checked"]);
  put(state, "n", 7);
  drop(state, "nope");
  console.log(JSON.stringify(state));
  put(state, "y", 8);
  console.log("not reached");
}
main();
