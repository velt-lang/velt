// The Node twin of tests/golden/lang/unknown_held_any_writes.velt; its .out is what Node 22 prints.
"use strict";
function set(x) {
    x.a = 2;
}
function narrowed(x) {
    if (typeof x === "object" && x !== null) {
        x.a = 3;
    }
}
function same(x) {
    return x;
}
class Held {
    h = { a: 1 };
    read() {
        return this.h;
    }
}
function main() {
    const o = { a: 1 };
    const w = o;
    w.a = 9;
    console.log(o.a, w);
    set(o);
    console.log(o.a);
    narrowed(o);
    console.log(o.a);
    const u = o;
    same(u).s = "added";
    console.log(o.s, JSON.stringify(o));
    const held = new Held();
    const r = held;
    r.read().a = 5;
    console.log(held.h.a);
    const list = [o, held.h];
    for (const x of list) {
        x.a = 10;
    }
    const kept = new Map([["o", o]]);
    kept.get("o").a = 11;
    console.log(o.a, held.h.a);
    const other = { a: o.a };
    const c = other;
    c.a = 12;
    console.log(o.a, other.a);
}
main();
