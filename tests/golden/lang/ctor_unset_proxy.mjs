// The Node twin of tests/golden/lang/ctor_unset_proxy.velt; its .out is what Node 22 prints.
"use strict";
// A field a constructor let escape unset, read through a `Proxy` of the object (#4082): with a
// `get` trap calling `Reflect.get` it is `undefined`; without one, a member of it stops with
// Node's TypeError. Node's output: the TypeScript twin is ctor_unset_proxy.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function probe(a) {
    const p = new Proxy(a, {
        get(t, k) {
            return Reflect.get(t, k);
        },
    });
    console.log(p.box === undefined);
    const q = new Proxy(a, {});
    console.log(q.box.v);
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
