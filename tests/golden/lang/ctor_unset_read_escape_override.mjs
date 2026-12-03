// The Node twin of tests/golden/lang/ctor_unset_read_escape_override.velt; its .out is what Node 22 prints.
"use strict";
// The base constructor's closure calls an override that reads a subclass field during
// `super()` (#4082): the read stops with a TypeError, as Node throws one. Node's output: the
// TypeScript twin is ctor_unset_read_escape_override.mjs.
class Base {
    cb;
    constructor() {
        this.cb = () => this.show();
        console.log("before");
        console.log(this.cb());
        this.cb = () => 0;
    }
    show() {
        return 0;
    }
}
class Sub extends Base {
    m;
    constructor() {
        super();
        this.m = new Map();
    }
    show() {
        return this.m.size;
    }
}
new Sub();
console.log("not reached");
