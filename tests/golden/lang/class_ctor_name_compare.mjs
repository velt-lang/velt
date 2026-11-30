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
