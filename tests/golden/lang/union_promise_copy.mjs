// A copy of a union with a promise among its members, where the program makes no promise.

const o = { a: [1] };
const p = { ...o };
console.log(p.a, o.a);
const xs = [];
const ys = [...xs, ...xs];
console.log(ys.length);

const a = o;
console.log(a.a.length);
const none = [];
console.log(none.length);
