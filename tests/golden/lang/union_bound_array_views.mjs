// The Node twin of tests/golden/lang/union_bound_array_views.velt; its .out is what Node 22 prints.
// A value of a type parameter as its union bound where the bound holds read-only arrays of a
// union that mixes primitives and read-only arrays, recursively too (sigx's `KeyValue = string |
// KeyTuple`, `KeyJson = string | readonly KeyJson[]`, #4815): each member is tested exactly or
// seen as a read-only view, so the value converts as TypeScript relates it.

function up (g) {
  return g;
}
function show(k) {
  return typeof k === "string" ? k : "[" + k.map((e) => show(e)).join(",") + "]";
}
function keyed (key) {
  const g = key;
  return show(g());
}
function flat (k) {
  return k;
}
const nested = [["x", "y"], ["z"]];
console.log(show(up(() => "a")()));
console.log(show(up(() => ["a", "b"])()));
console.log(show(up(() => nested)()));
console.log(show(up(() => [["deep", ["er"]], "s"])()));
const id = "42";
console.log(keyed(() => "user"), keyed(() => ["user", id]));
const f = flat([1, "two", [3, "four"]]);
console.log(typeof f === "string" ? f : f.length);
