// Node twin of tests/golden/lang/any_delete_defined_caller_catch.velt.
const d = { x: 1 };
Object.defineProperty(d, "k", { value: 1 });
function del(o, k) {
  delete o[k];
}
try {
  del([1], "length");
} catch (e) {
  console.log("caller", e.message);
}
try {
  del(d, "k");
} catch (e) {
  console.log("caller", e.message);
}
