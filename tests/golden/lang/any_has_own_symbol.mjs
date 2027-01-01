const KEY = Symbol("s");
const OTHER = Symbol("t");
const o = {
    [KEY]: 2,
    a: 1
};
console.log(Object.hasOwn(o, KEY), KEY in o, Object.hasOwn(o, "a"), Object.hasOwn(o, "b"), Object.hasOwn(o, OTHER));
const e = {};
console.log(Object.hasOwn(e, KEY), Object.hasOwn(e, Symbol.iterator), Object.hasOwn(e, "toString"));
class C {
    [KEY] = 1;
    [OTHER]() {
        return 1;
    }
    get [Symbol.toStringTag]() {
        return "C";
    }
}
const c = new C();
console.log(Object.hasOwn(c, KEY), Object.hasOwn(c, OTHER), OTHER in c, Object.hasOwn(c, Symbol.toStringTag));
const r = JSON.parse('{"a":1}');
const ra = r;
ra[KEY] = 5;
console.log(Object.hasOwn(ra, KEY), Object.hasOwn(ra, OTHER), Object.prototype.hasOwnProperty.call(ra, KEY));
const with1 = {
    n: 1,
    [KEY]: "x"
};
const without = {
    n: 1
};
console.log(Object.hasOwn(with1, KEY), Object.hasOwn(without, KEY));
const pick = [
    KEY,
    OTHER
];
for (const k of pick){
    console.log(Object.hasOwn(ra, k));
}
const later = {};
console.log(Object.hasOwn(later, KEY), KEY in later);
later[KEY] = 1;
console.log(Object.hasOwn(later, KEY), KEY in later, later[KEY], o[KEY]);
console.log(Object.hasOwn(later, KEY));
