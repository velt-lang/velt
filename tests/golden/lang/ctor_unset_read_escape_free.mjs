// The Node twin of tests/golden/lang/ctor_unset_read_escape_free.velt; its .out is what Node 22 prints.
"use strict";
// `this` handed to a function before the constructor assigns a field the function reads
// (#4082): the read stops with a TypeError, as Node throws one. Node's output: the TypeScript
// twin is ctor_unset_read_escape_free.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function peek(a) {
    return a.box.v;
}
class A {
    box;
    constructor() {
        console.log("before");
        console.log(peek(this));
        this.box = new Box(1);
    }
}
const late = (a) => a.box.v;
console.log("after", late(new A()));
