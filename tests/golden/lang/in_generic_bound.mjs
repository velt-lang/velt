// `in` in a generic body and `Reflect.has` on object types, where the program also converts a
// `B` to an `A` by copying its fields: tests that see no difference between the copy and the
// original stay legal, and answer as Node does.
function hasX(a) {
  return "x" in a;
}
function hasY(a) {
  return "y" in a;
}
function has(a, k) {
  return k in a;
}
const b = { x: 1, y: 2 };
// The copies: tested only for "x", which they have.
const a = b;
console.log(hasX(a), hasX(b), Reflect.has(a, "x"));
// `T` inferred: no copy, the `B` itself.
const keys = ["y", "z"];
console.log(hasY(b), has(b, keys[0]), has(b, keys[1]));
// An `A` made as one.
const plain = { x: 3 };
console.log(hasX(plain), hasX(plain), Reflect.has(plain, "x"));
console.log(Reflect.has(b, "y"), Reflect.has(b, keys[0]), Reflect.has(b, keys[1]));
