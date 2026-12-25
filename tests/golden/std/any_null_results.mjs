// check: no leaks
// What a std method gives through `any` where there is nothing: `null` where JavaScript's gives
// `null` (`exec`, `match`, `Headers.get`), `undefined` where it gives that (`Map.get`, `find`).
// Before, all gave `undefined`.
const z = "abc";
const g = /x/g;
const s = "abc";
console.log(z.match(/x/g), z.match(/x/g) === null, s.match(g), z.match(/b/g), z.match(/x/));
const re = /x(y)?/;
console.log(re.exec("q"), re.exec("q") === null, re.exec("x")[1]);
const h = new Headers();
const u = new URLSearchParams("a=1");
console.log(h.get("x"), u.get("x"), u.get("a"));
const e = new Event("x");
const d = new Date(NaN);
console.log(e.target, d.toJSON());
const a = [1, 2];
const m = new Map                       ([["a", null]]);
console.log(a.find((x) => x > 5), a.at(9), m.get("a"), m.get("b"));
