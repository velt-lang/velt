// The Node twin of tests/golden/lang/ctor_unset_destructure_method.velt; its .out is what Node 22 prints.
"use strict";
// A method the constructor calls destructures a field before the constructor assigns it
// (#4082): `const { box } = this` tests the field's slot and stops with a TypeError, as Node
// throws one at `box.v`. Node's output: the TypeScript twin is ctor_unset_destructure_method.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class A {
    box;
    constructor() {
        console.log("before");
        this.show();
        this.box = new Box(1);
    }
    show() {
        const { box } = this;
        console.log(box.v);
    }
}
new A();
console.log("not reached");
