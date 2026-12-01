// The Node twin of tests/golden/lang/ctor_init_logical.velt; its .out is what Node 22 prints.
"use strict";
// A constructor's `||=` / `??=` on a nullable field, a `do` loop with `continue`, and a `return`
// in a `try` whose `finally` assigns the field: each counts as tsc counts it (#4082).
class Box {
    v;
    constructor(v) { this.v = v; }
}
class C {
    box;
    n;
    constructor() { this.box ||= new Box(1); this.n ??= 3; console.log(this.box.v, this.n); }
}
class D {
    box;
    constructor() { this.box ??= new Box(1); console.log(this.box.v); }
}
class W {
    box;
    i;
    constructor(n) {
        this.i = 0;
        do {
            this.box = new Box(1);
            this.i++;
            if (this.i < 1)
                continue;
        } while (this.i < n);
        console.log(this.box.v);
    }
}
class F {
    box;
    constructor(n) {
        try {
            if (n > 0)
                return;
        }
        finally {
            this.box = new Box(7);
        }
        console.log("end", this.box.v);
    }
}
new C();
new D();
new W(3);
console.log(new F(1).box.v);
new F(0);
