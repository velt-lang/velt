// The Node twin of tests/golden/lang/ctor_unset_update.velt; its .out is what Node 22 prints.
"use strict";
// A member update through a field a constructor let escape unset (#4082): `a.box.v = 5`,
// `a.box.v++` and `a.box.v += 3` work on a set field and stop with Node's TypeError on an unset
// one. Node's output: the TypeScript twin is ctor_unset_update.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function poke(a, k) {
    if (k === 0) {
        a.box.v = 5;
    }
    else if (k === 1) {
        a.box.v++;
    }
    else {
        a.box.v += 3;
    }
    console.log("poked", a.box.v);
}
class A {
    box;
    constructor(set, k) {
        if (set) {
            this.box = new Box(2);
        }
        poke(this, k);
        this.box = new Box(1);
    }
}
new A(true, 0);
new A(true, 1);
new A(true, 2);
new A(false, 1);
console.log("not reached");
