// Node twin of class_ctor_name.velt (#4120): prints class_ctor_name.out.
"use strict";
// `x.constructor.name` of a class instance (#4120): its class's name, as in Node. A subclass's
// when a base-typed value holds one, through `this` too; an anonymous class's from the variable
// it is assigned to; a class of the standard library's by its JavaScript name. The receiver may
// be any expression (`new C()`, a call, an element), a cast to a class, or a value of a type
// parameter bounded by a class.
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
class A {
    x = 1;
}
class C extends A {
}
function make() {
    return new C();
}
function gen(t) {
    return t.constructor.name;
}
const arr = [new A(), new C()];
console.log(make().constructor.name, arr[1].constructor.name, new C().constructor.name);
const c = new C();
console.log(c.constructor.name, gen(new C()), gen(new A()));
try {
    throw new RangeError("r");
}
catch (e) {
    console.log(e.constructor.name);
}
