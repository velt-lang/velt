// The Node twin of tests/golden/lang/ctor_unset_call_named.velt; its .out is what Node 22 prints.
"use strict";
// A function given `this` calls a function field before the constructor assigns it (#4082):
// it stops with Node's TypeError, which names the call as written (`a.f is not a function`).
// Node's output: the TypeScript twin is ctor_unset_call_named.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function peek(a) {
    return a.f();
}
class A {
    f;
    constructor() {
        console.log("before");
        console.log(peek(this));
        this.f = () => 1;
    }
}
new A();
console.log("not reached");
