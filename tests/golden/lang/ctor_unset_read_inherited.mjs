// The Node twin of tests/golden/lang/ctor_unset_read_inherited.velt; its .out is what Node 22 prints.
"use strict";
// A constructor's read of a field the method it calls reads through a method its class
// inherits (#4082): the stop gives the member's name, as Node does.
console.log("start");
class Base {
    v;
    constructor(v) { this.v = v; }
    len() { return this.v; }
}
class Box extends Base {
    constructor(v) { super(v); }
}
class Sub extends Base {
    constructor() { super(2); }
    len() { return 7; }
}
class C {
    box;
    constructor() { this.show(); this.box = new Box(1); }
    show() { console.log(this.box.len()); }
}
new Sub();
new C();
