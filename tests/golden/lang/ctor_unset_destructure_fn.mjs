// The Node twin of tests/golden/lang/ctor_unset_destructure_fn.velt; its .out is what Node 22 prints.
"use strict";
// A function given `this` destructures a field before the constructor assigns it (#4082):
// `const { box } = a` stops with a TypeError, as Node throws one at `box.v`. Node's output: the
// TypeScript twin is ctor_unset_destructure_fn.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function peek(a) {
    const { box } = a;
    return box.v;
}
class A {
    box;
    constructor() {
        console.log("before");
        console.log(peek(this));
        this.box = new Box(1);
    }
}
new A();
console.log("not reached");
