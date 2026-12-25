class Base {
    b = 1;
}
class Sub extends Base {
    s = 2;
}
class Other extends Base {
    o = 7;
}
const n = [1].length;
const p = { x: 1 };
const y = new Sub();
const z = new Other();
function when(c, v) {
    return (c && v);
}
console.log((n > 0 && p) === p, (n > 0 && n < 2 && { x: 3 }).x);
console.log((n > 0 && "a"), (n > 0 && [1, 2]).length, when(true, 4));
console.log((n > 0 && ((s) => s.length))("abc"));
const name = n > 0 ? "k" : "";
console.log((name && p).x, (n && p).x);
const m = new Map([["a", p]]);
console.log((m.has("a") && m.get("a")) === p);
// A `T` that allows the falsy value keeps it.
console.log((n > 5 && p), (n > 5 && "a"));
// With an `undefined` arm, and of a base class.
console.log((n > 1 ? undefined : n > 0 && p).x);
const held = n > 0 && y;
console.log((n > 0 && y).s, held.s);
console.log((n > 0 && (n > 1 ? y : z)) === z);
export {};
