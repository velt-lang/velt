// check: no leaks
// A key written on a record that a record holds (#7037): the write was lost with `r["x"]["n"]`, and
// refused with `r.x.n`.
const r = { x: { n: 1 } };
r["x"]["n"] = 2;
console.log(r);
r.x.n = 3;
r.x["m"] = 4;
r["x"].k = 5;
const held = r["x"];
held["n"] = 7;
held.p = 8;
console.log(r, held === r.x);
r.x.n += 10;
r["x"]["n"]++;
--r.x.m;
r.x.fresh ??= 1;
r["x"]["fresh"] ??= 2;
const k = "x";
const j = "n";
r[k][j] *= 2;
delete r[k]["m"];
delete r.x.k;
console.log(r);
const texts = { x: { n: 1 } };
texts.x.n = "a text on the heap, long enough";
texts["x"]["o"] = { deep: [1] };
texts.x.o.deep.push(2);
texts.x.n += "!";
texts.x.count = 1;
texts.x.count++;
console.log(texts);
const deep = { a: { b: { c: 1 } } };
deep.a.b.c = 2;
deep["a"]["b"]["d"] = 3;
deep.a["e"] = { f: 1 };
console.log(deep, JSON.stringify(deep));
class Counts {
    by = {};
    add(user, page) {
        this.by[user] ??= {};
        this.by[user][page] = (this.by[user][page] ?? 0) + 1;
    }
}
const counts = new Counts();
counts.add("ann", "home");
counts.add("ann", "home");
counts.add("bo", "help");
console.log(counts.by);
function put(p, x, y, v) {
    p[x][y] = v;
    return (p[x][y] = v + 1);
}
const parsed = JSON.parse('{"x":{"n":1}}');
console.log(put(parsed, "x", "u", 4), parsed);
// The record is the one there before the value ran.
let from = { x: { n: 1 } };
const old = from;
from.x.n = (from = { x: { n: 50 } }, 9);
console.log(old, from);
// The record's key, the inner key and the value run in that order, once.
const order = [];
const outer = () => {
    order.push("outer");
    return "x";
};
const inner = () => {
    order.push("inner");
    return "n";
};
const value = () => {
    order.push("value");
    return 4;
};
r[outer()][inner()] = value();
r[outer()][inner()] += value();
r[outer()][inner()]++;
console.log(r.x.n, order.join(" "));
// Records in arrays, arrays in them, optional, `null` and read-only ones, number keys, a tuple.
const listed = [{ x: { n: 1 } }];
listed[0]["x"]["n"] = 5;
listed[0].x.m = 6;
const arrays = { x: { l: [1] } };
arrays["x"]["l"] = [2, 3];
arrays.x.l[0] = 9;
arrays.x.k = [];
const maybe = { x: { n: 1 }, y: null };
maybe["x"]["n"] = 2;
if (maybe.x) {
    maybe.x.m = 3;
}
const fixed = { x: { n: 1 } };
fixed["x"]["n"] = 2;
fixed.x.m = 3;
const numbers = { 1: { 2: 3 } };
numbers[1][2]++;
numbers[1][5] = 6;
const pairs = { x: [{ n: 1 }, "s"] };
pairs["x"][0]["n"] = 2;
pairs.x[0].m = 3;
console.log(listed, arrays, maybe, fixed, numbers, pairs);
export {};
