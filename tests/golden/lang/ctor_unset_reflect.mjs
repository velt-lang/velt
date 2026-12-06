// The Node twin of tests/golden/lang/ctor_unset_reflect.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// Reflection over an object whose constructor let `this` escape before assigning a field
// (#4082): `Object.keys`, `values`, `entries`, a spread into `any` and `JSON.stringify` of it read
// the unset field as `undefined`, as Node does. Node's output: the TypeScript twin is
// ctor_unset_reflect.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    const x = a;
    console.log(Object.keys(x).join(","));
    console.log(Object.values(x).length);
    console.log(Object.entries(x).length);
    const s = { ...x };
    console.log(Object.keys(s).join(","));
    console.log(JSON.stringify(x));
    const eq = a === a;
    console.log(eq);
}
class A {
    n;
    box;
    constructor(set) {
        this.n = 3;
        if (set) {
            this.box = new Box(2);
        }
        probe(this);
        this.box = new Box(1);
    }
}
new A(true);
new A(false);
console.log("end");
