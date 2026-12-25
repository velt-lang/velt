class Point {
    x = 1;
}
class Named extends Point {
    name = "n";
}
function kind(target) {
    const ctor = target.constructor;
    const collection = ctor === Map || ctor === Set || ctor === WeakMap || ctor === WeakSet;
    return collection ? "collection" : "plain";
}
console.log(kind(new Map()), kind(new Set()), kind(new WeakSet()));
console.log(kind({
    a: 1
}), kind(new Point()), kind([
    1
]), kind(()=>1));
function classOf(value) {
    const c = value.constructor;
    if (c === Named) {
        return "Named";
    }
    return c === Point ? "Point" : c === Object ? "Object" : "another";
}
console.log(classOf(new Point()), classOf(new Named()), classOf({
    q: 1
}), classOf([
    1
]));
const base = new Named();
console.log(classOf(base), kind(base));
function nameOf(value) {
    return value.constructor.name;
}
console.log(nameOf(new Named()), nameOf([
    1
]), nameOf({}), nameOf(new Map()));
function own(value) {
    const c = value.constructor;
    return typeof c === "function" ? "a function" : String(c);
}
console.log(own({
    constructor: 5
}), own({
    a: 1
}));
function maybe(value) {
    return value?.constructor === Map;
}
console.log(maybe(undefined), maybe(new Map()), maybe({
    a: 1
}));
class Held {
    value;
    constructor(value){
        this.value = value;
    }
    async isSet() {
        await null;
        const c = this.value.constructor;
        return c === Set;
    }
}
async function main() {
    console.log(await new Held(new Set([
        1
    ])).isSet(), await new Held({
        s: 1
    }).isSet());
}
main();
