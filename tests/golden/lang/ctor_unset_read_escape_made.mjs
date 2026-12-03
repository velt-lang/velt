// The Node twin of tests/golden/lang/ctor_unset_read_escape_made.velt; its .out is what Node 22 prints.
"use strict";
// A method the constructor calls returns a closure that reads a field before the constructor
// assigns it (#4082): the read stops with a TypeError, as Node throws one. Node's output: the
// TypeScript twin is ctor_unset_read_escape_made.mjs.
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
        console.log(this.mk()());
        this.box = new Box(1);
    }
    mk() {
        return () => this.box.v;
    }
}
new A();
console.log("not reached");
