const xs = [
    1,
    2
];
const o = {
    a: 1
};
class C {
}
const c = new C();
const f = ()=>1;
const m = new Map();
const d = new Date(0);
const s = "s";
const n = null;
const u = undefined;
const nm = 4;
console.log(xs instanceof Object, o instanceof Object, c instanceof Object, f instanceof Object);
console.log(m instanceof Object, d instanceof Object, s instanceof Object, n instanceof Object, u instanceof Object, nm instanceof Object);
class D extends C {
}
function wide(v) {
    if (v instanceof Object) {
        return typeof v + " object";
    }
    return typeof v + " no";
}
for (const v of [
    xs,
    o,
    new D(),
    f,
    m,
    s,
    n,
    u,
    nm,
    Symbol("q"),
    Promise.resolve(1),
    true
]){
    console.log(wide(v));
}
function gen(v) {
    return v instanceof Object;
}
console.log(gen([
    1
]), gen("a"), gen(3), gen({
    a: 1
}), gen(null), gen(()=>2));
function mixed(v) {
    if (v instanceof Object) {
        return Array.isArray(v) ? "arr " + v.length : "obj " + v.q;
    }
    return v === null ? "null" : v.toUpperCase();
}
console.log(mixed("a"), mixed([
    1,
    2
]), mixed({
    q: 3
}), mixed(null));
let count = 0;
function next() {
    count++;
    return [
        count
    ];
}
console.log(next() instanceof Object, count, !(next() instanceof Object), count);
console.log([
    1
] instanceof Object, ({
    a: 1
}) instanceof Object, new C() instanceof Object, f instanceof Function);
