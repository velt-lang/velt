// The Node twin of tests/golden/lang/ctor_unset_any_map.velt; its .out is what Node 22 prints.
"use strict";
// A `Map` field a constructor let escape unset, read through `any` (#4082): `x.m.size` stops
// with Node's TypeError. Node's output: the TypeScript twin is ctor_unset_any_map.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    const x = a;
    console.log(x.m.size);
    console.log(x.f());
}
class A {
    m;
    f;
    constructor(set) {
        if (set) {
            this.m = new Map();
            this.f = () => 7;
        }
        probe(this);
        this.m = new Map();
        this.f = () => 1;
    }
}
new A(true);
new A(false);
console.log("not reached");
