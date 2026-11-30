// Node twin of class_ctor_name.velt (#4120): prints class_ctor_name.out.
"use strict";
// `x.constructor.name` of a class instance (#4120): its class's name, as in Node. A subclass's
// when a base-typed value holds one, through `this` too; an anonymous class's from the variable
// it is assigned to; a class of the standard library's by its JavaScript name.
class Base {
    hello() {
        return this.constructor.name;
    }
}
class Sub extends Base {
}
const Anon = class {
};
const b = new Sub();
const s = new Sub();
const a = new Anon();
console.log(b.constructor.name, s.constructor.name, a.constructor.name, b.hello());
const m = new Map();
const err = new RangeError("r");
console.log(m.constructor.name, err.constructor.name);
try {
    throw new TypeError("x");
}
catch (e) {
    console.log("typed", e.constructor.name);
}
