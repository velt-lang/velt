// Node twin of class_ctor_value.velt (#4129): prints class_ctor_value.out.
"use strict";
// `x.constructor` as a value of a class instance, an interface's value and an array (#4129), as
// in Node: the object of the class held (a subclass's through its base), so `===` with the class,
// `typeof` and `Set` membership read as in Node. (Its `.name` once stored is not supported yet,
// as for any class object held by an `any`.)
class A {
}
class B extends A {
}
class N {
    label() {
        return "n";
    }
}
const a = new B();
const k = a.constructor;
console.log(a.constructor === B, a.constructor === A, typeof k, k === B);
const i = new N();
console.log(i.constructor === N, typeof [1, 2].constructor, new A().constructor === A);
function make() {
    return new A();
}
console.log(make().constructor === A, a.constructor === B);
const seen = new Set();
seen.add(new B().constructor);
seen.add(a.constructor);
seen.add(new A().constructor);
console.log(seen.size);
