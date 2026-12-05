// The Node twin of tests/golden/lang/ctor_unset_read_escape_static.velt; its .out is what Node 22 prints.
"use strict";
// `this` handed to a static method before the constructor assigns a field the method reads
// (#4082): the read stops with a TypeError, as Node throws one. Node's output: the TypeScript
// twin is ctor_unset_read_escape_static.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class A {
    box;
    constructor(early) {
        if (!early) {
            this.box = new Box(3);
        }
        console.log("peek", A.peek(this));
        this.box = new Box(1);
    }
    static peek(a) {
        return a.box.v;
    }
}
new A(false);
new A(true);
console.log("not reached");
