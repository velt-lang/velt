// An overload set held as `any` is called with a tuple or a record only its implementation's type
// names: the argument is viewed as one.
function f(x, t) { return t ? t[1] + t[0] : x; }
const s = f;
const u = s;
const xs = [1, "z"];
console.log(u(1), u(2, xs));
function g(x, t) { return t ? t["k"] : x; }
const s2 = g;
const u2 = s2;
const o = { k: 7 };
console.log(u2(1), u2(2, o));
