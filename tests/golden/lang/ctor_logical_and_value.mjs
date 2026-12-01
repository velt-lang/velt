// The Node twin of tests/golden/lang/ctor_logical_and_value.velt; its .out is what Node 22 prints.
"use strict";
// `&&=` as a value in a constructor, on a class field that is unset: Node gives `undefined`,
// which a `Box` field has no value for, so the program stops with a TypeError (#4082). A set
// field gives the assigned value. Node's output: the TypeScript twin is
// ctor_logical_and_value.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class A {
    box;
    constructor(c) {
        if (c) {
            this.box = new Box(5);
        }
        const r = (this.box &&= new Box(2));
        console.log("r", r.v);
        this.box = new Box(1);
    }
}
new A(true);
new A(false);
console.log("not reached");
