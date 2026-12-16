// A copy of a `B` as an `A`, spread into an object whose type declares "y" and sets it after the
// spread: `in` tests the literal's own "y", the same as Node's.
const b = { x: 1, y: 2 };
const a = b;
const r = { ...a, y: 5 };
console.log("y" in r, "z" in r, r.x, r.y);
