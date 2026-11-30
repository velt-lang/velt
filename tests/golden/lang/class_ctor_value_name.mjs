// Node twin of class_ctor_value_name.velt (#4140): prints class_ctor_value_name.out.
"use strict";
// The name of a class object read from a stored x.constructor (#4140).
class A {
    a = 1;
}
class B extends A {
    b = 2;
}
class S {
    static count = 3;
}
const Anon = class {
};
function nameOf(k) {
    return k.name;
}
const a = new B();
const k = a.constructor;
console.log(k.name);
console.log(nameOf(new A().constructor), nameOf(k));
const s = new S();
console.log(s.constructor.name, nameOf(s.constructor));
const m = new Map();
const mk = m.constructor;
console.log(mk.name);
const xs = [1, 2];
console.log(xs.constructor.name, nameOf(xs.constructor));
const n = 5;
const nk = n.constructor;
console.log(nk.name);
const an = new Anon();
const ak = an.constructor;
console.log(JSON.stringify(ak.name));
const ks = [a.constructor, s.constructor, mk];
console.log(ks.map((c) => c.name).join(","));
