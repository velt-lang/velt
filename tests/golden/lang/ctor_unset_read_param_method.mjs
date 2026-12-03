// The Node twin of tests/golden/lang/ctor_unset_read_param_method.velt; its .out is what Node 22 prints.
"use strict";
// A field of type `T`, instantiated with a class, read through a method the constructor calls
// before it assigns the field (#4082): the read stops with a TypeError, as Node throws one.
// Node's output: the TypeScript twin is ctor_unset_read_param_method.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class G {
    v;
    constructor(a, show) {
        console.log("before");
        console.log(show(this.get()));
        this.v = a;
    }
    get() {
        return this.v;
    }
}
new G(new Box(1), (b) => "box" + b.v);
console.log("not reached");
