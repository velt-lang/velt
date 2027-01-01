"use strict";
// What an argument or an expected type says of `R` in `R | undefined`, its own `null` included.
function f(x, d) {
    return x === undefined ? d() : x;
}
function g(x, d) {
    return x === null ? d() : x;
}
function h(x) {
    return x;
}
function k(x) {
    return x === undefined ? [] : [x];
}
function b(x, d) {
    return x ?? d;
}
function un(n) {
    return n === 0 ? null : n === 1 ? undefined : "s";
}
for (const n of [0, 1, 2]) {
    const a = f(un(n), () => null);
    console.log(a);
    const d = h(un(n));
    console.log(d);
    console.log(k(un(n)));
    console.log(b(un(n), "d"));
    const m = new Map([
        ["a", null],
        ["b", "x"],
    ]);
    console.log(h(m.get("a")), h(m.get("b")), h(m.get("c")));
}
class Sig {
    v;
    constructor(v) {
        this.v = v;
    }
    get() {
        return this.v;
    }
    or(f) {
        return f(this.v);
    }
}
const s = new Sig(null);
const z = s.or((t) => t);
console.log(z, s.or((t) => t));
// Beside other members of the union too.
async function w(v) {
    return await v;
}
function one(v, d) {
    return v === undefined ? d : Array.isArray(v) ? v[0] : v;
}
function later(n) {
    return n === 0 ? Promise.resolve(null) : n === 1 ? undefined : n === 2 ? null : Promise.resolve("p");
}
async function waits() {
    for (const n of [0, 1, 2, 3]) {
        console.log(await w(un(n)), await w(later(n)), one(un(n), "d"));
    }
}
void waits();
