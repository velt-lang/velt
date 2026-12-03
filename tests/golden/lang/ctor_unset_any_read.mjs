// The Node twin of tests/golden/lang/ctor_unset_any_read.velt; its .out is what Node 22 prints.
"use strict";
// A field a constructor let escape unset, read through `any` (#4082): the read gives `undefined`,
// as in Node, and a member of it stops with Node's TypeError. Node's output: the TypeScript
// twin is ctor_unset_any_read.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    const x = a;
    const b = x.box;
    console.log(b === undefined ? "u" : "d");
    console.log(x.box.v);
}
class A {
    box;
    constructor(set) {
        if (set) {
            this.box = new Box(2);
        }
        probe(this);
        this.box = new Box(1);
    }
}
new A(true);
new A(false);
console.log("not reached");
