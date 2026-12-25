// A named function passed as a callback: a generic one whose result decides the method's type
// parameter, and one that takes the index as a `number` (#5632), as an arrow does.
function id(x) {
    return x;
}
function wrap(x) {
    return [x];
}
console.log([1, 2].map(id), ["a"].map(wrap), ["a"].flatMap(wrap), [[1], [2, 3]].flatMap(id));
Promise.resolve(4).then(id).then((v) => console.log(v));
function truthy(x) {
    return !!x;
}
function isDef(x) {
    return x !== null;
}
console.log([0, 1, 2].filter(truthy), ["", "b"].some(truthy), [1, null, 2].filter(isDef));
console.log(Array.from([1, 2], id), Array.from(new Set(["s"]), wrap));
function pair(a, b) {
    return [a, b];
}
const ps = ["a", "b", "c"].map(pair);
console.log(ps[1][1] / 2, ps);
function each(x, i) {
    console.log(x, i / 4);
}
["x", "y"].forEach(each);
[true].forEach(each);
new Map([["k", 1]]).forEach(each2);
new Set(["s"]).forEach(each3);
function each2(v, k) {
    console.log(k, v);
}
function each3(v) {
    console.log(v);
}
class Util {
    static half(x, i) {
        return x + i / 2;
    }
    static dup(x) {
        return [x, x];
    }
}
console.log([1, 2].map(Util.half), [1, 2].flatMap(Util.dup), Array.from("ab", row1));
function row1(c, i) {
    return c + i / 2;
}
const add = (a, b) => a + b;
console.log([1, 2, 3].reduce(add), [1, 2, 3].reduce(add, 0.5));
function sumI(acc, x, i) {
    return acc + x * i / 2;
}
console.log([1, 2, 3].reduce(sumI, 0), [1, 2, 3].reduceRight(sumI, 0));
const fm = (x, i) => x + i / 2;
console.log(["m", "n"].map(fm));
async function load(x) {
    return x;
}
async function loadI(x, i) {
    return x + i / 2;
}
async function asyncs() {
    console.log(await Promise.all([1, 2].map(load)), await Promise.all([1, 2].map(loadI)));
    const r = await Promise.resolve({ a: 1 }).then(load);
    console.log(r.a);
}
asyncs();
class A {
    id;
    constructor(id) {
        this.id = id;
    }
}
function idOf(n) {
    return n.id;
}
console.log([new A(3), new A(4)].map(idOf), [{ id: 9, z: 1 }].map(idOf));
function mk(n) {
    return { v: n };
}
console.log([1].map(mk).map(({ v }) => v + 1), ["s"].map(mk)[0].v.length);
function same(a, b) {
    return a === b;
}
console.log([1, 1].map(same));
const u = new Uint8Array([1, 2]);
function dbl(x, i) {
    return x + i / 2;
}
console.log(u.map(dbl), new Float64Array([1, 2]).map(dbl));
// A module variable's function is read once, before the calls.
let current = (x, i) => x + i / 2;
const change = (x, i) => {
    current = (a, b) => -1;
    return x + i / 2;
};
current = change;
console.log([1, 2, 3].map(current));
// What a generic function returns is the object it was given.
const objects = [{ a: 1, b: { c: 2 } }];
objects.map(id)[0].b.c = 3;
Array.from(objects, id)[0].a = 9;
console.log(objects, objects.map(id)[0] === objects[0]);
