// Node twin of class_ctor_name_compare.velt (#4139): prints class_ctor_name_compare.out.
"use strict";
// x.constructor.name compared with a literal and as a switch discriminant (#4139).
class A {
    a = 1;
}
class B extends A {
    b = 2;
}
class C {
    c = 3;
}
class N {
    label() {
        return "n";
    }
}
function isB(x) {
    return x.constructor.name === "B";
}
function kind(x) {
    switch (x.constructor.name) {
        case "A":
            return "an A";
        case "B":
            return "a B";
        case "C":
            return "a C";
        default:
            return "other";
    }
}
function named(x) {
    return x.constructor.name == "N";
}
function notArray(xs) {
    return xs.constructor.name !== "Array";
}
function plain(c) {
    switch (c.constructor.name) {
        case "C":
            return "plain C";
    }
    return "?";
}
function bound(x) {
    return x.constructor.name;
}
function boundIs(x) {
    return x.constructor.name === "C";
}
console.log(isB(new A()), isB(new B()));
console.log(kind(new A()), kind(new B()), kind(new C()));
console.log(named(new N()));
console.log(notArray([1, 2]));
console.log(plain(new C()));
console.log(bound(new A()), bound(new B()), bound(new C()));
console.log(boundIs(new B()), boundIs(new C()));
console.log(new B().constructor.name === "B", (new C()).constructor.name != "C");
// x?.constructor.name and other optional chains compared with a literal and switched on.
class Leaf {
    n = 1;
}
class Base {
    k = 0;
}
class Mid extends Base {
}
class Holder {
    h = new Leaf();
    b = new Mid();
}
const maybe = Math.random() < 2 ? new Leaf() : undefined;
const none = Math.random() > 2 ? new Leaf() : undefined;
const mh = Math.random() < 2 ? new Holder() : undefined;
console.log(maybe?.constructor.name === "Leaf", none?.constructor.name === "Leaf");
console.log(mh?.h.constructor.name === "Leaf", mh?.b.constructor.name !== "Base");
console.log(mh?.b.k === 0);
switch (maybe?.constructor.name) {
    case "Leaf":
        console.log("opt leaf");
}
switch (none?.constructor.name) {
    case "Leaf":
        break;
    default:
        console.log("none");
}
// An optional call and an optional index in the chain.
class OA {
    a = 1;
}
class OB extends OA {
}
const fa = Math.random() < 2 ? () => new OB() : undefined;
const fn = Math.random() > 2 ? () => new OB() : undefined;
console.log(fa?.().constructor.name === "OB", fn?.().constructor.name === "OB");
switch (fa?.().constructor.name) {
    case "OB":
        console.log("ob");
        break;
    default:
        console.log("d");
}
const oxs = [new OA(), null];
console.log(oxs?.[0]?.constructor.name === "OA", oxs?.[1]?.constructor.name === "OA");
