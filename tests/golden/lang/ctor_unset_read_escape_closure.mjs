// The Node twin of tests/golden/lang/ctor_unset_read_escape_closure.velt; its .out is what Node 22 prints.
"use strict";
// A closure the constructor calls reaches a method that reads a field before the constructor
// assigns it (#4082): once `this` leaves the constructor's straight-line code, the field's
// reads elsewhere are tested, and this one stops with a TypeError, as Node throws one. Node's
// output: the TypeScript twin is ctor_unset_read_escape_closure.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class A {
    box;
    constructor() {
        const f = () => this.read();
        console.log("before");
        console.log(f());
        this.box = new Box(1);
    }
    read() {
        return this.box.v;
    }
}
new A();
console.log("not reached");
