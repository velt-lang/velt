// The Node twin of tests/golden/lang/ctor_unset_any_call.velt; its .out is what Node 22 prints.
"use strict";
// A function field a constructor let escape unset, called through `any` (#4082): `x.f()` stops
// with Node's `x.f is not a function`. Node's output: the TypeScript twin is
// ctor_unset_any_call.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    const x = a;
    console.log(x.f());
}
class A {
    f;
    constructor(set) {
        if (set) {
            this.f = () => 7;
        }
        probe(this);
        this.f = () => 1;
    }
}
new A(true);
new A(false);
console.log("not reached");
