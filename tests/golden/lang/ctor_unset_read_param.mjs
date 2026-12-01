// The Node twin of tests/golden/lang/ctor_unset_read_param.velt; its .out is what Node 22 prints.
"use strict";
// A field of type `T`, instantiated with a class, read in a closure the constructor calls
// before it assigns the field (#4082): the read is tested for this instantiation and stops with
// a TypeError, as Node throws one. Node's output: the TypeScript twin is
// ctor_unset_read_param.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class G {
    v;
    constructor(a, show) {
        const f = () => show(this.v);
        console.log("before");
        console.log(f());
        this.v = a;
    }
}
new G(new Box(1), (b) => "box" + b.v);
console.log("not reached");
