// The Node twin of tests/golden/std/bigint_type_only.velt (the same program without its types).
function isPrimitive(value) {
  return value === null || (typeof value !== "object" && typeof value !== "function");
}
const v = 5;
if (isPrimitive(v)) {
  console.log("primitive", v);
}
console.log(isPrimitive({}), isPrimitive("s"));
function kind(x) {
  if (isPrimitive(x)) {
    return `primitive ${typeof x}`;
  }
  return "object";
}
console.log(kind(1), kind([1]), kind({ a: 1 }));
