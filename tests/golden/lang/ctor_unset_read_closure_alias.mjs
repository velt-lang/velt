// The Node twin of tests/golden/lang/ctor_unset_read_closure_alias.velt; its .out is what Node 22 prints.
"use strict";
// A nested function the constructor creates reads a field before it is assigned, through
// another reference to the object (`const self = this`; #4082): the read stops the program with
// Node's `TypeError`. Called after the assignment, it reads the value.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class C {
    box;
    constructor(early) {
        const self = this;
        function g() {
            return self.box.v;
        }
        if (early) {
            console.log(g());
        }
        this.box = new Box(3);
        console.log("after", g());
    }
}
new C(false);
new C(true);
