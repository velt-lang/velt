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
// A name past any inline string size, read, kept, compared and dropped many times: the
// class object's own string stays (no leak, no double free).
class AVeryLongClassNameThatGoesWellPastAnyInlineStringSize_And_Then_Some_More_Characters_To_Be_Sure {
    v = 1;
}
class Shortie {
    w = 2;
}
const la = new AVeryLongClassNameThatGoesWellPastAnyInlineStringSize_And_Then_Some_More_Characters_To_Be_Sure();
const lk = la.constructor;
const keptNames = [];
let sameNames = 0;
for (let i = 0; i < 200; i++) {
    const n1 = lk.name;
    const n2 = lk.name;
    if (n1 === n2) {
        sameNames++;
    }
    if (i % 50 === 0) {
        keptNames.push(lk.name);
    }
}
console.log(sameNames, keptNames.length, keptNames[0] === keptNames[3], keptNames[2].length);
console.log(lk.name);
const ls = new Shortie();
const lks = ls.constructor;
console.log(lks.name, lks.name === "Shortie");
console.log(lk);
try {
    lk();
}
catch (e) {
    console.log("call", e.message);
}
console.log(lk.name.length, String(lk.name).toUpperCase().length);
