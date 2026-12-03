// The Node twin of tests/golden/lang/ctor_first_logical.velt; its .out is what Node 22 prints.
"use strict";
// A constructor's first `??=` / `||=` of a field, before anything could have assigned it
// (#4082): JavaScript reads `undefined` and assigns, as tsc accepts, so it is the plain
// assignment, for a number, string, boolean and class field, also as a value. After an
// assignment, or a method call that may assign, it tests the field as usual.
class Box {
    v;
    constructor(v) { this.v = v; }
}
class N {
    n;
    constructor() { this.n ||= 3; console.log("N", this.n); }
}
class SB {
    s;
    b;
    constructor() { this.s ||= "dflt"; this.b ||= true; console.log("SB", this.s, this.b); }
}
class Q {
    n;
    constructor() { this.n ??= 3; console.log("Q", this.n); }
}
class B {
    box;
    constructor() { this.box ??= new Box(1); console.log("B", this.box.v); }
}
class V {
    box;
    constructor() { const x = (this.box ??= new Box(9)); console.log("V", x.v, this.box.v); }
}
class Later {
    n;
    constructor() { this.n = 0; this.n ||= 4; console.log("Later", this.n); }
}
class Init {
    n;
    constructor(set) { this.init(set); this.n ||= 3; console.log("Init", this.n); }
    init(set) { if (set)
        this.n = 5; }
}
new N();
new SB();
new Q();
new B();
new V();
new Later();
new Init(true);
new Init(false);
