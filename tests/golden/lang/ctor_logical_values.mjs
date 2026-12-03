// The Node twin of tests/golden/lang/ctor_logical_values.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// More constructor `??=` / `||=` shapes after code that may have assigned the field (#4082):
// as a value, inside a closure the constructor calls, on a type parameter instantiated with a
// class, after `this` handed to another constructor or read through an alias, and in a loop
// that runs again after the operator. Each one is Node's. Node's output: the TypeScript twin is
// ctor_logical_values.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
function use(b) {
    return b.v;
}
class AsValue {
    box;
    other;
    m;
    constructor(c) {
        if (c) {
            this.box = new Box(5);
            this.other = new Box(5);
            this.m = new Map([["a", 1]]);
        }
        const b = (this.box ??= new Box(9));
        const u = use((this.other ||= new Box(1)));
        const n = (this.m ??= new Map()).size;
        console.log("AsValue", b.v, this.box.v, u, n);
    }
}
class InClosure {
    box;
    constructor(c) {
        if (c) {
            this.box = new Box(7);
        }
        const f = () => {
            this.box ??= new Box(2);
        };
        f();
        this.box ??= new Box(9);
        console.log("InClosure", this.box.v);
    }
}
class G {
    v;
    constructor(c, a, b) {
        if (c) {
            this.v = a;
        }
        this.v ??= b;
    }
}
class Setter {
    constructor(c) {
        c.n = 5;
    }
}
class Handed {
    n;
    constructor() {
        new Setter(this);
        this.n ||= 3;
        console.log("Handed", this.n);
    }
}
class AliasGetter {
    n;
    constructor() {
        const me = this;
        const x = me.g;
        this.n ||= 3;
        console.log("AliasGetter", x, this.n);
    }
    get g() {
        this.n = 7;
        return 1;
    }
}
class Looped {
    n;
    s;
    box;
    constructor() {
        this.s = "";
        for (let i = 0; i < 2; i++) {
            this.n ||= 3;
            this.s = this.s + this.n;
            this.n = 7;
        }
        this.n = 7;
        let i = 0;
        do {
            this.box ??= new Box(i + 1);
            i++;
        } while (i < 3);
        console.log("Looped", this.s, this.box.v);
    }
}
new AsValue(false);
new AsValue(true);
new InClosure(false);
new InClosure(true);
console.log("G", new G(false, new Box(1), new Box(2)).v.v, new G(true, new Box(1), new Box(2)).v.v);
new Handed();
new AliasGetter();
new Looped();
