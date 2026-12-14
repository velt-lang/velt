// Reads through `any`s beside a copy made `any`: the copy's own key, and keys of an `any` that
// never holds the copy (literal, bracket and run-time keys), read what Node reads; so do
// `Reflect.get`, `Reflect.has`, `Object.hasOwn`, `Reflect.ownKeys` and
// `Reflect.getOwnPropertyDescriptor` of them, beside the same calls on the copy.
const b = { x: 1, y: 2 };
const a = b;
const x = a;
const other = { y: 5, z: 6 };
const k = ["z"];
const n = x.x;
const m = other.y;
const p = other["y"];
const q = other[k[0]];
console.log(n, m, p, q);
const g = Reflect.get(other, "y");
const h = Reflect.get(other, k[0]);
const i = Reflect.get(x, "x");
console.log(g, h, i);
console.log(Reflect.has(other, "y"), Reflect.has(other, k[0]), Reflect.has(x, "x"));
console.log(Object.hasOwn(other, "y"), Object.hasOwn(other, k[0]), Object.hasOwn(x, "x"));
console.log(
  Reflect.ownKeys(other).join(","),
  Reflect.getOwnPropertyDescriptor(other, "y") !== undefined,
  Reflect.getOwnPropertyDescriptor(x, "x") !== undefined,
);
