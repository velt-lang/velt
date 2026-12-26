// Object types with a function field shaped as a callback of std's array, string and map methods, but
// for one parameter: declaring one, with or without a value, changes nothing for those methods.

const three = { f: (a, b, c) => a + b + c.length };
const text = { f: (a, b, c) => a + b + c };
const folds = { f: (acc, x, i, xs) => acc + x + i + xs.length };
const xs = [3, 1, 2];
console.log(three.f(1, 2, "abc"), text.f("a", 1, "b"), folds.f(1, 2, 3, "four"));
console.log(xs.map((x, i, all) => x + i + all.length));
console.log(xs.filter((x, i) => x > i).length, xs.reduce((a, x, i, all) => a + x + i + all.length, 0));
console.log([...xs].sort((a, b) => a - b), xs.find((x) => x < 3), xs.some((x) => x > 2));
xs.forEach((x, i, all) => console.log(x, i, all.length));
console.log("a-b".replace(/-/, (m, at, whole) => `${m}${at}${whole}`));
new Map([["k", 1]]).forEach((v, k, m) => console.log(v, k, m.size));
