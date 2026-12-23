// An `any` key of `in` (#5441) with a defined accessor, after a `typeof` test, in a callback and
// read from an `any`.
const r = { a: 1 };
Object.defineProperty(r, "acc", { get: () => 5, configurable: true });
for (const k of ["acc", "a", "no", 1]) {
  console.log(k in r);
}
const k = "a";
if (typeof k === "string" && k in r) {
  console.log(k.length);
}
if (typeof k === "object" && k in r) {
  console.log("never");
}
const ks = (["a", "b", 2]).filter((x) => x in r);
console.log(ks);
const nested = { inner: { z: 1 } };
const ob = { key: "z" };
console.log(ob.key in nested.inner, ob["key"] in nested.inner, ob.missing in nested.inner);
