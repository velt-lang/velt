// The Node twin of tests/golden/lang/ctor_unset_read_closure.velt; its .out is what Node 22 prints.
"use strict";
// A closure the constructor creates and calls reads a field before it is assigned (#4082): the
// read stops the program with Node's `TypeError`, as a method's does.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class C {
    box;
    constructor() {
        const f = () => this.box.v;
        console.log("before");
        console.log(f());
        this.box = new Box(3);
    }
}
new C();
