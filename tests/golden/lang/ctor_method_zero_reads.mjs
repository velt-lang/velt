// The Node twin of tests/golden/lang/ctor_method_zero_reads.velt; its .out is what Node 22 prints.
"use strict";
// A method the constructor calls reads fields whose slot may hold 0 once assigned (an enum, a
// literal union, a tuple, an object, a type parameter): they read their value, and before the
// assignment a type parameter's field reads its zero (#4082).
var Color;
(function (Color) {
    Color[Color["Red"] = 0] = "Red";
    Color[Color["Green"] = 1] = "Green";
})(Color || (Color = {}));
var Dir;
(function (Dir) {
    Dir["Up"] = "up";
    Dir["Down"] = "down";
})(Dir || (Dir = {}));
class E {
    f;
    d;
    l;
    t;
    o;
    constructor(first) {
        if (first)
            this.show();
        this.f = Color.Red;
        this.d = Dir.Up;
        this.l = "a";
        this.t = [0, 0];
        this.o = { x: 0, y: 0 };
        this.show();
    }
    show() { console.log(this.f, this.d, this.l, this.t[0], this.o.x); }
}
class Early {
    v;
    constructor(x, first) { if (first)
        this.show(); this.v = x; this.show(); }
    show() { console.log("early", this.v); }
}
new E(false);
new Early(0, false);
new Early(false, false);
