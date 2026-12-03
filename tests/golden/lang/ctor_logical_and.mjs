// The Node twin of tests/golden/lang/ctor_logical_and.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// `&&=` in a constructor on a class or `Map` field that may be unset leaves it unset, as Node
// does; and `??=` / `||=` / `&&=` on a field of type `T` keep their test for a set `0` or
// `false` (#4082). Node's output: the TypeScript twin is ctor_logical_and.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class AndAssign {
    box;
    m;
    constructor(c) {
        if (c) {
            this.box = new Box(5);
            this.m = new Map([["a", 1]]);
        }
        this.box &&= new Box(2);
        this.m &&= new Map();
        this.box ??= new Box(7);
        this.m ??= new Map([
            ["x", 1],
            ["y", 2],
        ]);
        console.log("aa", this.box.v, this.m.size);
    }
}
class G {
    v;
    w;
    x;
    constructor(c, a, b) {
        if (c) {
            this.v = a;
            this.w = a;
            this.x = a;
        }
        this.v ??= b;
        this.w ||= b;
        this.x &&= b;
        this.x ??= b;
    }
}
new AndAssign(false);
new AndAssign(true);
const n = new G(true, 0, 5);
console.log("number", n.v, n.w, n.x);
const n2 = new G(true, 3, 5);
console.log("number", n2.v, n2.w, n2.x);
const f = new G(true, false, true);
console.log("boolean", f.v, f.w, f.x);
const b = new G(true, new Box(1), new Box(2));
console.log("box", b.v.v, b.w.v, b.x.v);
const u = new G(false, new Box(1), new Box(2));
console.log("box unset", u.v.v, u.w.v, u.x.v);
