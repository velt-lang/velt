// The Node twin of tests/golden/lang/ctor_logical_paths.velt; its .out is what Node 22 prints.
"use strict";
// check: no leaks
// A constructor's `??=` / `||=` on a field after code that may have assigned it (#4082): it reads
// the field as it is, never a compile error (tsc accepts it). A class, `Map` or function field
// tests its slot, so it is Node's in every shape; a number, string or boolean field reads what
// the code before wrote, or its zero (the classes docs). Only straight-line code before it makes
// the first one an assignment: a destructuring default, a call, `this` handed on, a getter, an
// earlier write, a field with a default or a branch each keep the test. Node's output: the
// TypeScript twin is ctor_logical_paths.mjs.
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class Defaults {
    n;
    a;
    constructor(o) {
        const { a = (this.n = 3) } = o;
        this.a = a;
        this.n ??= 1;
        console.log("Defaults", this.n, this.a);
    }
}
class DefaultCall {
    n;
    a;
    constructor(o) {
        const { a = this.init() } = o;
        this.a = a;
        this.n ??= 1;
        console.log("DefaultCall", this.n, this.a);
    }
    init() {
        this.n = 5;
        return 2;
    }
}
class DefaultBox {
    box;
    a;
    constructor(o) {
        const { a = (this.box = new Box(3)) } = o;
        this.a = a;
        this.box ??= new Box(1);
        console.log("DefaultBox", this.box.v, this.a.v);
    }
}
class DefaultArray {
    n;
    a;
    constructor(xs) {
        const [a = (this.n = 3)] = xs;
        this.a = a;
        this.n ||= 1;
        console.log("DefaultArray", this.n, this.a);
    }
}
class AfterInit {
    box;
    other;
    constructor() {
        this.init();
        this.box ??= new Box(1);
        this.other ||= new Box(2);
        console.log("AfterInit", this.box.v, this.other.v);
    }
    init() {
        this.box = new Box(5);
    }
}
class Branch {
    box;
    constructor(c) {
        if (c) {
            this.box = new Box(1);
        }
        this.box ??= new Box(3);
        console.log("Branch", this.box.v);
    }
}
class Caught {
    box;
    constructor(t) {
        try {
            this.box = make(t);
        }
        catch (e) {
            console.log("caught");
        }
        this.box ??= new Box(1);
        console.log("Caught", this.box.v);
    }
}
function make(t) {
    if (t) {
        throw new Error("no");
    }
    return new Box(2);
}
class ViaClosure {
    box;
    cb;
    constructor() {
        this.cb = () => {
            this.box = new Box(5);
        };
        const f = this.cb;
        f();
        this.box ??= new Box(1);
        console.log("ViaClosure", this.box.v);
        // The closure holds `this`: drop it so the object can be freed.
        this.cb = () => { };
    }
}
class ViaMap {
    m;
    constructor(pre) {
        if (pre) {
            this.m = new Map([["k", 1]]);
        }
        this.m ??= new Map();
        console.log("ViaMap", this.m.size);
    }
}
class Earlier {
    n;
    constructor() {
        this.n = 1;
        this.n ||= 4;
        console.log("Earlier", this.n);
    }
}
class Aliased {
    n;
    constructor() {
        const me = this;
        me.n = 5;
        this.n ||= 3;
        console.log("Aliased", this.n);
    }
}
class P {
    init() {
        this.hook();
    }
    hook() { }
}
class SuperCall extends P {
    n;
    constructor() {
        super();
        super.init();
        this.n ||= 3;
        console.log("SuperCall", this.n);
    }
    hook() {
        this.n = 5;
    }
}
class Short {
    n;
    constructor(c) {
        c && (this.n = 5);
        this.n ||= 3;
        console.log("Short", this.n);
    }
}
class Handed {
    n;
    constructor() {
        setHanded(this);
        this.n ||= 3;
        console.log("Handed", this.n);
    }
}
function setHanded(c) {
    c.n = 5;
}
class Getter {
    n;
    constructor() {
        const x = this.g;
        this.n ||= 3;
        console.log("Getter", x, this.n);
    }
    get g() {
        this.n = 1;
        return 7;
    }
}
class Defaulted {
    n = 1;
    s = "a";
    constructor() {
        this.n ??= 4;
        this.s ||= "z";
        console.log("Defaulted", this.n, this.s);
    }
}
class NullableAfterCall {
    box;
    constructor() {
        this.init();
        this.box ??= new Box(1);
        console.log("NullableAfterCall", this.box.v);
    }
    init() {
        console.log("init");
    }
}
new Defaults({});
new DefaultCall({});
new DefaultBox({});
new DefaultArray([]);
new AfterInit();
new Branch(true);
new Branch(false);
new Caught(false);
new Caught(true);
new ViaClosure();
new ViaMap(true);
new ViaMap(false);
new Earlier();
new Aliased();
new SuperCall();
new Short(true);
new Handed();
new Getter();
new Defaulted();
new NullableAfterCall();
