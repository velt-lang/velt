const o = {
    a: 1
};
class C {
    x = 1;
    m() {
        return 1;
    }
}
const c = new C();
const an = {
    "3": 1,
    q: 2
};
const arr = [
    5,
    6
];
const anyArr = arr;
const keys = [
    "a",
    "b",
    "x",
    "m",
    3,
    "q",
    0,
    7,
    null,
    [
        "a"
    ],
    "length"
];
for (const k of keys){
    console.log(String(k), Object.hasOwn(o, k), Object.hasOwn(c, k), Object.hasOwn(an, k), Object.hasOwn(anyArr, k), Object.prototype.hasOwnProperty.call(o, k));
}
const log = [];
class K {
    toString() {
        log.push("key");
        return "a";
    }
}
function f() {
    log.push("o");
    return o;
}
function g() {
    log.push("k");
    return new K();
}
console.log(Object.hasOwn(f(), g()), log.join());
