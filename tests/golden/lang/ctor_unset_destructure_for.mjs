// The Node twin of tests/golden/lang/ctor_unset_destructure_for.velt; its .out is what Node 22 prints.
"use strict";
// A `for`-of pattern destructures a field of an object whose constructor hasn't assigned it
// yet (#4082): read set, then unset, it stops with a TypeError, as Node throws one at `box.v`.
// Node's output: the TypeScript twin is ctor_unset_destructure_for.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
const all = [];
function sum() {
    let s = 0;
    for (const { box } of all) {
        s += box.v;
    }
    return s;
}
class A {
    box;
    constructor(early) {
        all.push(this);
        if (!early) {
            this.box = new Box(2);
        }
        console.log("sum", sum());
        this.box = new Box(1);
    }
}
new A(false);
new A(true);
console.log("not reached");
