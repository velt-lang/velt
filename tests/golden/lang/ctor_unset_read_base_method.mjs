// The Node twin of tests/golden/lang/ctor_unset_read_base_method.velt; its .out is what Node 22 prints.
"use strict";
// A method the constructor calls reads a field it hasn't assigned yet through a method the
// field's class inherits, with no override, called directly on the upcast receiver (#4082): the
// stop names the member, as Node does.
class Base {
    v;
    constructor(v) {
        this.v = v;
    }
    len() {
        return this.v;
    }
}
class Box extends Base {
    constructor(v) {
        super(v);
    }
}
class C {
    box;
    constructor() {
        this.show();
        this.box = new Box(1);
    }
    show() {
        console.log(this.box.len());
    }
}
console.log("start");
new C();
