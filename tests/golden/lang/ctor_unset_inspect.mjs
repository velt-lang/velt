// The Node twin of tests/golden/lang/ctor_unset_inspect.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// `console.log` of an object whose constructor let `this` escape before assigning its fields
// (#4082): an unset field prints `undefined`, as in Node. Node's output: the TypeScript twin is
// ctor_unset_inspect.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    console.log(a);
}
class A {
    box;
    m;
    constructor(set) {
        if (set) {
            this.box = new Box(2);
            this.m = new Map();
        }
        probe(this);
        this.box = new Box(1);
        this.m = new Map();
    }
}
console.log("start");
new A(true);
console.log("set ok");
new A(false);
console.log("unset end");
