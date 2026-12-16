// An `any` holding an `A` made by copying a `B`'s fields, read through, beside an `any` that
// never holds the copy: tests and key listings of the other `any` show nothing of the copy.
const b = { x: 1, y: 2 };
const a = b;
const x = a;
const other = { q: 1 };
const n = x.x;
console.log("y" in other, Reflect.has(other, "q"), Object.keys(other).length, n);
console.log(Object.values(other).length, Object.entries(other).length);
