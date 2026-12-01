// Node twin of class_ctor_name_more.velt (#4129): prints class_ctor_name_more.out.
"use strict";
class A {
    label() {
        return "a";
    }
}
class B {
    label() {
        return "b";
    }
}
class Leaf {
}
class Base {
}
class Mid extends Base {
}
const v = Math.random() < 2 ? new B() : new A();
const i = new A();
const xs = [1, 2];
const ss = ["a"];
const items = [new B(), new A()];
console.log(v.constructor.name, i.constructor.name, xs.constructor.name, ss.constructor.name);
console.log(items[0].constructor.name, [1, 2].constructor.name, new Leaf().constructor.name);
const b = new Mid();
console.log(b.constructor.name, new Base().constructor.name, new Map().constructor.name);
for (const it of items) {
    console.log(it.constructor.name, it.label());
}
let calls = 0;
function side() {
    calls++;
    return new Mid();
}
function id(x, s) {
    return s.length > 0 ? x : new Base();
}
console.log(side().constructor.name, calls);
console.log(id(new Mid(), id(new Base(), id(new Mid(), "x").constructor.name).constructor.name).constructor.name);
const plain = { constructor: { name: "own" } };
console.log(plain.constructor.name);
