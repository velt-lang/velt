// Node twin of any_push_arrays.velt.
// An array passed to `push`, `unshift` or `splice` of an array held as `any` becomes an element of
// the array's own type, also where the program converts no other `any` to that type (#5849).
const g = [];
const a = g;
const x = [1];
console.log(a.push(x), a.push([2, 3], [4]));
console.log(g.length, g[0][0], g[1].join(), g[2].length);
// It is the array itself.
x.push(5);
console.log(g[0].join());
g[0].push(6);
console.log(x.length, x[2]);

const s = [["s"]];
const b = s;
console.log(b.unshift(["t", "u"]));
console.log(s[0].join(), s[1].join());

const w = [[1], [2]];
const c = w;
console.log(c.splice(1, 1, [7], [8, 9]).length);
console.log(w.length, w[1].join(), w[2].join());

const t = [];
const d = t;
d.push([1, "x"]);
console.log(t[0][0], t[0][1]);

const n = [];
const e = n;
e.push([1, 2], null);
const n0 = n[0];
console.log(n0 === null ? "null" : n0.join(), n[1] === null);

const u = [];
const f = u;
f.push([3], "x");
const u0 = u[0];
console.log(typeof u0 === "string" ? u0 : "" + u0.length, u[1]);

const deep = [];
const h = deep;
h.push([[1], [2, 3]]);
console.log(deep[0][1].join());
