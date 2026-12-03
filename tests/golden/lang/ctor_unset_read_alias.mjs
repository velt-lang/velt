// The Node twin of tests/golden/lang/ctor_unset_read_alias.velt; its .out is what Node 22 prints.
"use strict";
// The escaping constructor reads its own field through an alias (`const me = this`, `[this][0]`)
// (#4082): set, the reads give the value; unset, they stop with Node's TypeError. Node's output:
// the TypeScript twin is ctor_unset_read_alias.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class A {
    box;
    constructor(k) {
        const me = this;
        const arr = [this];
        if (k === 0) {
            this.box = new Box(4);
        }
        console.log("alias", me.box.v);
        console.log("array", arr[0].box.v);
        this.box = new Box(1);
    }
}
new A(0);
new A(1);
console.log("not reached");
