// The Node twin of tests/golden/lang/ctor_unset_read_helper.velt; its .out is what Node 22 prints.
"use strict";
// Another class's constructor, given `this`, reads a field before the first constructor
// assigns it (#4082): the read stops with Node's TypeError. Node's output: the TypeScript twin
// is ctor_unset_read_helper.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class Helper {
    n;
    constructor(a) {
        this.n = a.box.v;
    }
}
class A {
    box;
    h;
    constructor() {
        console.log("before");
        this.h = new Helper(this);
        this.box = new Box(1);
    }
}
new A();
console.log("not reached");
