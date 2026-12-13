// Reads through `any`s beside a copy made `any`: the copy's own key, and keys of an `any` that
// never holds the copy (literal, bracket and run-time keys), read what Node reads.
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
